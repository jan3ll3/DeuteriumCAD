#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.txt: the licence of every third-party package in
Cargo.lock (every platform, build and test tools included), with the licence
and notice texts each package ships, and the fonts bundled with the
interface.

Run from the repository root after changing dependencies:

    python tools/third_party_notices.py

It reads `cargo metadata --locked` and the packages' sources in the cargo
registry (fetched by any build). Identical texts are written once, preceded
by the packages they cover. A package that ships no licence file gets the
standard text of its licence, taken from another package that ships it.
"""

import json
import os
import re
import subprocess
import sys
from collections import OrderedDict

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "THIRD-PARTY-NOTICES.txt")
LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|notice|copyright|unlicense)([-_.].*)?$", re.I)
# Fonts the interface bundles: their licences sit beside them.
FONT_PACKAGES = {"epaint_default_fonts"}


def metadata():
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
    ).stdout
    return json.loads(out)


def read(path):
    with open(path, "rb") as f:
        data = f.read()
    return data.decode("utf-8", errors="replace").replace("\r\n", "\n").strip()


def licence_texts(pkg):
    """(file name, text) for every licence or notice file the package ships."""
    root = os.path.dirname(pkg["manifest_path"])
    found = []
    for name in sorted(os.listdir(root)):
        path = os.path.join(root, name)
        if os.path.isfile(path) and LICENSE_FILE.match(name):
            found.append((name, read(path)))
    if pkg.get("license_file"):
        path = os.path.join(root, pkg["license_file"])
        if os.path.isfile(path) and all(n != os.path.basename(path) for n, _ in found):
            found.append((pkg["license_file"], read(path)))
    if pkg["name"] in FONT_PACKAGES:
        fonts = os.path.join(root, "fonts")
        if os.path.isdir(fonts):
            for name in sorted(os.listdir(fonts)):
                if name.lower().endswith(".txt"):
                    found.append((f"fonts/{name}", read(os.path.join(fonts, name))))
    return found


def spdx_ids(expr):
    return [t for t in re.split(r"[\s()/]+|\bOR\b|\bAND\b|\bWITH\b", expr or "") if t and t not in ("OR", "AND", "WITH")]


def normalize(text):
    return re.sub(r"\s+", " ", text).strip()


def main():
    meta = metadata()
    packages = sorted(
        (p for p in meta["packages"] if p.get("source")),
        key=lambda p: (p["name"].lower(), p["version"]),
    )
    shipped = {p["id"]: licence_texts(p) for p in packages}
    # A standard text per licence id, from a package that ships one file of it.
    standard = {}
    for p in packages:
        ids = spdx_ids(p.get("license"))
        files = shipped[p["id"]]
        # One licence and one file: that file is its text.
        if len(ids) == 1 and len(files) == 1:
            standard.setdefault(ids[0], files[0][1])
            continue
        for lid in ids:
            if lid in standard:
                continue
            for name, text in files:
                n = name.lower()
                key = lid.lower().split("-")[0]
                if key in n and len(files) <= 3:
                    standard[lid] = text
                    break
    # Group identical texts.
    groups = OrderedDict()
    missing = []
    for p in packages:
        label = f"{p['name']} {p['version']}"
        texts = shipped[p["id"]]
        if not texts:
            ids = [i for i in spdx_ids(p.get("license")) if i in standard]
            if not ids:
                missing.append(label)
                continue
            # The first licence offered, as the package's licence text.
            texts = [(f"{ids[0]} (standard text; the package ships no licence file)", standard[ids[0]])]
        for name, text in texts:
            key = normalize(text)
            entry = groups.setdefault(key, {"text": text, "users": []})
            entry["users"].append(f"{label} ({name})")
    lines = [
        "THIRD-PARTY NOTICES",
        "",
        "DeuteriumCAD includes or is built with the third-party software listed",
        "below. Each package is listed with its licence (as an SPDX expression);",
        "where a package offers a choice of licences, DeuteriumCAD uses it under",
        "a permissive one (MIT, Apache-2.0, BSD, Zlib or ISC). The licence and",
        "notice texts the packages ship follow the list, each text once, preceded",
        "by the packages it covers.",
        "",
        "The interface bundles the fonts Ubuntu Light (Ubuntu Font Licence 1.0),",
        "Noto Emoji (SIL Open Font License 1.1), Hack (MIT, Bitstream Vera) and",
        "an emoji icon font (MIT), through the epaint_default_fonts package; their",
        "licences are among the texts below.",
        "",
        "Generated by tools/third_party_notices.py from Cargo.lock.",
        "",
        "=" * 78,
        "PACKAGES",
        "=" * 78,
        "",
    ]
    for p in packages:
        repo = p.get("repository") or p.get("homepage") or ""
        lines.append(f"{p['name']} {p['version']}  [{p.get('license') or 'see licence file'}]  {repo}".rstrip())
    lines += ["", "=" * 78, "LICENCE AND NOTICE TEXTS", "=" * 78, ""]
    for entry in groups.values():
        lines.append("-" * 78)
        lines += [f"  {u}" for u in entry["users"]]
        lines += ["-" * 78, "", entry["text"], ""]
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines).rstrip() + "\n")
    print(f"{len(packages)} packages, {len(groups)} distinct texts -> {os.path.relpath(OUT, ROOT)}")
    if missing:
        print("no licence text found for:", ", ".join(missing), file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
