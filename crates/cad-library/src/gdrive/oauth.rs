//! Google OAuth 2.0 for an installed application (feature `gdrive`): the
//! browser consent flow with a loopback redirect and PKCE, the code
//! exchange, and token refresh. The scope is `drive.file`, which only sees
//! the files DeuteriumCAD itself created.
//!
//! The application supplies its OAuth client id (and secret, which Google
//! issues for desktop clients but does not treat as confidential), opens the
//! consent URL in the user's browser and keeps the refresh token.

use super::TokenSource;
use crate::{LibraryError, LibraryResult};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The scope requested.
pub const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

/// The OAuth client of this application.
#[derive(Clone, Debug)]
pub struct Client {
    /// The client id from the Google Cloud console.
    pub client_id: String,
    /// The client secret (desktop clients get one; it may be empty).
    pub client_secret: String,
}

/// A consent request in progress: the URL to open and the listener waiting
/// for Google's redirect.
pub struct Consent {
    /// Open this in the browser.
    pub url: String,
    verifier: String,
    redirect: String,
    listener: TcpListener,
    client: Client,
}

/// Tokens of an account.
#[derive(Clone, Debug, Default)]
pub struct Tokens {
    /// The long-lived token the application keeps.
    pub refresh_token: String,
    /// The current access token (may be empty or expired).
    pub access_token: String,
    /// When `access_token` expires (seconds since the epoch).
    pub expires: u64,
}

fn percent(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn base64url(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.len();
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let v = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(v >> 18) as usize & 63] as char);
        out.push(T[(v >> 12) as usize & 63] as char);
        if n > 1 {
            out.push(T[(v >> 6) as usize & 63] as char);
        }
        if n > 2 {
            out.push(T[v as usize & 63] as char);
        }
    }
    out
}

/// SHA-256 (FIPS 180-4), for the PKCE challenge.
fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().enumerate().take(16) {
            *word = u32::from_be_bytes([
                block[4 * i],
                block[4 * i + 1],
                block[4 * i + 2],
                block[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (i, v) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn random_bytes(n: usize) -> Vec<u8> {
    // Not a CSPRNG, but the verifier only has to be unguessable by a
    // bystander for the seconds the consent takes: mix the clock, the
    // process id and addresses, then hash.
    let mut seed = Vec::new();
    seed.extend_from_slice(&crate::now().to_le_bytes());
    seed.extend_from_slice(
        &std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0)
            .to_le_bytes(),
    );
    seed.extend_from_slice(&std::process::id().to_le_bytes());
    let marker = 0u8;
    seed.extend_from_slice(&(&marker as *const u8 as usize).to_le_bytes());
    let mut out = Vec::new();
    let mut counter = 0u32;
    while out.len() < n {
        let mut s = seed.clone();
        s.extend_from_slice(&counter.to_le_bytes());
        out.extend_from_slice(&sha256(&s));
        counter += 1;
    }
    out.truncate(n);
    out
}

impl Consent {
    /// Starts a consent: binds a loopback port and builds the URL.
    pub fn start(client: &Client) -> LibraryResult<Consent> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let redirect = format!("http://127.0.0.1:{port}/");
        let verifier = base64url(&random_bytes(48));
        let challenge = base64url(&sha256(verifier.as_bytes()));
        let state = base64url(&random_bytes(12));
        let url = format!(
            "{AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&access_type=offline&prompt=consent&state={}",
            percent(&client.client_id),
            percent(&redirect),
            percent(SCOPE),
            challenge,
            state
        );
        Ok(Consent {
            url,
            verifier,
            redirect,
            listener,
            client: client.clone(),
        })
    }

    /// Waits up to `timeout` for the browser redirect, then exchanges the
    /// code for tokens.
    pub fn wait(self, timeout: Duration) -> LibraryResult<Tokens> {
        self.listener.set_nonblocking(true)?;
        let start = Instant::now();
        let code = loop {
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let line = req.lines().next().unwrap_or_default();
                    let query = line
                        .split_whitespace()
                        .nth(1)
                        .and_then(|p| p.split_once('?'))
                        .map(|(_, q)| q)
                        .unwrap_or_default();
                    let mut code = None;
                    let mut error = None;
                    for pair in query.split('&') {
                        if let Some((k, v)) = pair.split_once('=') {
                            match k {
                                "code" => code = Some(v.to_string()),
                                "error" => error = Some(v.to_string()),
                                _ => {}
                            }
                        }
                    }
                    let body = if code.is_some() {
                        "DeuteriumCAD is connected to your Google Drive. You can close this tab."
                    } else {
                        "DeuteriumCAD was not connected. You can close this tab."
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    if let Some(c) = code {
                        break c;
                    }
                    if let Some(e) = error {
                        return Err(LibraryError::Format(format!("Google refused: {e}")));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if start.elapsed() > timeout {
                        return Err(LibraryError::Format(
                            "no answer from the browser in time".into(),
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => return Err(e.into()),
            }
        };
        exchange(&self.client, &code, &self.verifier, &self.redirect)
    }
}

fn token_request(form: &[(&str, &str)]) -> LibraryResult<Tokens> {
    let body: Vec<String> = form
        .iter()
        .map(|(k, v)| format!("{}={}", percent(k), percent(v)))
        .collect();
    let mut resp = ureq::post(TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(body.join("&").as_bytes())
        .map_err(|e| LibraryError::Format(format!("Google token endpoint: {e}")))?;
    let v: Value = resp
        .body_mut()
        .read_json()
        .map_err(|e| LibraryError::Format(format!("Google token endpoint: {e}")))?;
    let access = v["access_token"].as_str().unwrap_or_default().to_string();
    if access.is_empty() {
        return Err(LibraryError::Format(format!(
            "Google token endpoint: {}",
            v["error_description"]
                .as_str()
                .or(v["error"].as_str())
                .unwrap_or("no access token")
        )));
    }
    Ok(Tokens {
        refresh_token: v["refresh_token"].as_str().unwrap_or_default().to_string(),
        access_token: access,
        expires: crate::now() + v["expires_in"].as_u64().unwrap_or(3600).saturating_sub(60),
    })
}

fn exchange(client: &Client, code: &str, verifier: &str, redirect: &str) -> LibraryResult<Tokens> {
    token_request(&[
        ("client_id", &client.client_id),
        ("client_secret", &client.client_secret),
        ("code", code),
        ("code_verifier", verifier),
        ("grant_type", "authorization_code"),
        ("redirect_uri", redirect),
    ])
}

/// A new access token from a refresh token.
pub fn refresh(client: &Client, refresh_token: &str) -> LibraryResult<Tokens> {
    let mut t = token_request(&[
        ("client_id", &client.client_id),
        ("client_secret", &client.client_secret),
        ("refresh_token", refresh_token),
        ("grant_type", "refresh_token"),
    ])?;
    if t.refresh_token.is_empty() {
        t.refresh_token = refresh_token.to_string();
    }
    Ok(t)
}

/// A [`TokenSource`] that refreshes the access token when it expires.
pub struct RefreshingTokens {
    client: Client,
    tokens: Mutex<Tokens>,
}

impl RefreshingTokens {
    /// From a stored refresh token (the first `token()` call refreshes).
    pub fn new(client: Client, tokens: Tokens) -> Self {
        Self {
            client,
            tokens: Mutex::new(tokens),
        }
    }

    /// The current tokens (to persist the refresh token).
    pub fn tokens(&self) -> Tokens {
        self.tokens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl TokenSource for RefreshingTokens {
    fn token(&self) -> LibraryResult<String> {
        let mut t = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        if t.access_token.is_empty() || crate::now() >= t.expires {
            if t.refresh_token.is_empty() {
                return Err(LibraryError::Format("not signed in to Google Drive".into()));
            }
            *t = refresh(&self.client, &t.refresh_token)?;
        }
        Ok(t.access_token.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_and_base64url_match_known_values() {
        let h = sha256(b"abc");
        assert_eq!(
            h.iter().map(|b| format!("{b:02x}")).collect::<String>(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(base64url(b"hello"), "aGVsbG8");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
        assert_eq!(percent("a b/c~"), "a%20b%2Fc~");
    }
}
