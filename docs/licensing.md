# Licensing and distribution

Notes for releasing DeuteriumCAD, including selling it. They describe what the
project uses and what its licences ask for; have them reviewed by a lawyer
before a commercial release.

## DeuteriumCAD's own licence

Not decided yet. Source files carry no licence headers.

## Third-party software

DeuteriumCAD's code is its own (the geometry kernel included), built with
open-source Rust packages: 494 third-party packages in `Cargo.lock`, counting
every platform and the build and test tools.

- **The notices.** `THIRD-PARTY-NOTICES.txt` at the repository's root lists
  every package with its licence and holds the licence and notice texts the
  packages ship (each text once). `tools/third_party_notices.py` writes it from
  `Cargo.lock`; run it after any dependency change
  (`python tools/third_party_notices.py`). The test
  `licences::tests::the_notices_list_every_package_in_the_lock_file` fails
  when a locked package is missing from it.
- **In the application.** The same text is built into `deuteriumcad` and shown in
  Help > About > Third-party licences, so every copy of the program carries it.
  Ship the file next to `deuteriumcad-mcp` (and in any installer or archive) too.
- **The licences are all permissive.** MIT or Apache-2.0 for most, then
  BSD-2-Clause and BSD-3-Clause, Zlib, ISC, BSL-1.0, Unicode-3.0, and
  CDLA-Permissive-2.0 for the root certificates. Two packages also offer GPL or
  LGPL as an alternative (`self_cell`, `r-efi`); DeuteriumCAD uses them under
  MIT or Apache-2.0.
- **What they allow.** Commercial use, sale and closed-source distribution are
  all allowed. There is no copyleft.
- **What they require.** Keep the copyright notices and licence texts with
  every distribution, which the notices file does. Apache-2.0 also asks for its
  packages' NOTICE files (included) and carries a patent clause that ends the
  licence for anyone suing over patents in that code.

## Fonts

The interface uses egui's bundled fonts, through `epaint_default_fonts`:

| Font | Licence |
|------|---------|
| Ubuntu Light | Ubuntu Font Licence 1.0 |
| Noto Emoji | SIL Open Font License 1.1 |
| Hack | MIT, with the Bitstream Vera licence |
| emoji-icon-font | MIT |

All four may be bundled with commercial software, provided their licence texts
go with it; the notices file includes them. The fonts may not be sold on their
own, and a modified font must not keep the original name. Changing the fonts
would not remove the notice requirement (open fonts generally carry one), so
change them for the product's look, not for licensing.

## Platforms and signing

- **Windows:** the platform the application is developed and used on. Signing
  the program is optional, but avoids SmartScreen warnings.
- **Linux:** CI builds and tests the workspace on Ubuntu; the desktop
  application has not been tried by hand there. It needs Wayland or X11, Vulkan
  or OpenGL, and OpenSSL for Google Drive hubs.
- **macOS:** not built yet. The code is written to be portable (Metal through
  wgpu, native file dialogs, and the system's window buttons in place of the
  custom title bar), but it needs a Mac or a macOS CI job to confirm.
  Distributing it outside the App Store needs Apple's signing and notarization,
  which needs the Apple Developer Program.

## Google Drive hubs (note for a commercial release)

The Data Panel can use a Google Drive folder as a hub (`cad-library`, the
`gdrive` feature, which the desktop application enables).

- **Cost and terms.** The Drive API is free, within Google's usage quotas.
  Commercial use is allowed under the Google APIs Terms of Service and the
  Google API Services User Data Policy (including its Limited Use
  requirements), which also require a privacy policy.
- **OAuth client.** Today each user supplies the client ID and secret of their
  own Google Cloud project when adding a Drive hub. A release would instead
  ship one OAuth client registered for DeuteriumCAD and pass Google's OAuth
  consent screen verification: app name, logo, homepage, privacy policy and a
  verified domain. Until then, sign-in shows an "unverified app" warning and is
  limited to 100 test users.
- **Scope.** The application asks for `drive.file`: only the files it creates
  or opens. That is not a restricted scope, so no annual third-party security
  assessment is needed (wider Drive access would need one).
- **Connections.** HTTPS goes through `ureq` and the operating system's TLS:
  SChannel on Windows, the Security framework on macOS and OpenSSL on Linux.
  OpenSSL is the one C library in a Linux build; moving `ureq` to a Rust TLS
  implementation would remove it.
- **Naming.** Where the interface or marketing names Google Drive, follow
  Google's branding guidelines.
