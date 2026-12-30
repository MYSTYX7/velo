#!/usr/bin/env python3
"""Write THIRD-PARTY-NOTICES.txt from the libraries Velo is built with.

Run it from the repository's root after Cargo.lock changes:

    python3 packaging/generate-notices.py

It lists what the window, the background service and the command line link on
Windows, Linux and macOS, with the licence files each library ships. Cargo has
to have downloaded all of them (`cargo fetch`).
"""

import hashlib
import json
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGETS = [
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
    "aarch64-apple-darwin",
]
LICENCE = re.compile(r"^(un)?licen[sc]e|^copying|^copyright|^notice", re.IGNORECASE)
NOT_TEXT = {".rs", ".py", ".html", ".toml", ".json", ".sh"}
RULE = "-" * 79


def linked():
    """(name, version) of every library that ends up in a program."""
    found = set()
    for target in TARGETS:
        tree = subprocess.run(
            ["cargo", "tree", "--locked", "-e", "normal", "--prefix", "none",
             "--target", target, "-p", "velo-gui", "-p", "velo-daemon",
             "-p", "velo-cli", "-f", "{p}"],
            cwd=ROOT, capture_output=True, text=True, check=True,
        ).stdout
        for line in tree.splitlines():
            match = re.match(r"(\S+) v(\S+)", line)
            if match:
                found.add(match.groups())
    return found


def licence_files(package):
    folder = Path(package["manifest_path"]).parent

    def own(at):
        return sorted(
            file for file in at.iterdir()
            if file.is_file() and LICENCE.match(file.name)
            and file.suffix.lower() not in NOT_TEXT
        )

    files = own(folder)
    # A library kept in a larger repository often has its licence at the top.
    # A checkout is known by its `.git`, or by Cargo's mark beside it.
    above = folder
    while not files and (package["source"] or "").startswith("git+"):
        if (above / ".cargo-ok").exists() or (above / ".git").exists():
            break
        above = above.parent
        files = own(above)
    # The C and C++ code inside a `-sys` library has a licence of its own.
    if package["name"].endswith("-sys") or "sys" in package["name"].split("-"):
        files += [
            file for file in sorted(folder.rglob("*"))
            if file.is_file() and file.parent != folder and LICENCE.match(file.name)
            and file.suffix.lower() not in NOT_TEXT | {".c", ".h", ".m4", ".cmake"}
        ]
    return files


def main():
    metadata = json.loads(subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=ROOT, capture_output=True, text=True, check=True,
    ).stdout)
    ours = {
        package["id"] for package in metadata["packages"]
        if Path(package["manifest_path"]).is_relative_to(ROOT / "crates")
    }
    wanted = linked()
    lines, texts = [], {}
    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if package["id"] in ours or (package["name"], package["version"]) not in wanted:
            continue
        marks = []
        for file in licence_files(package):
            text = file.read_bytes().decode("utf-8", "replace").replace("\r\n", "\n").strip("\n")
            mark = hashlib.sha256(text.encode()).hexdigest()[:10]
            texts.setdefault(mark, (file.name, text))
            if f"[{mark}]" not in marks:
                marks.append(f"[{mark}]")
        licence = (package["license"] or "see the licence text").replace("/", " OR ")
        licence = re.sub(r"\s+", " ", licence)
        where = f" — {package['repository']}" if package["repository"] else ""
        lines.append(
            f"- {package['name']} {package['version']} — {licence}{where}  "
            + (", ".join(marks) or "(licence named in package metadata)")
        )
    out = [
        "Velo — third-party notices",
        "==========================",
        "",
        "Velo is built with the open-source libraries listed below, on Windows, Linux",
        "and macOS together. Each is used under its licence; the licence texts follow",
        "the list. Libraries under the Mozilla Public License 2.0 (MPL-2.0) are used",
        "unmodified; their source code is available from crates.io and from the",
        "repository listed beside each.",
        "",
        f"{len(lines)} libraries.",
        "",
        *lines,
        "",
        "",
        "Licence texts",
        "=============",
        "",
    ]
    for mark in sorted(texts):
        name, text = texts[mark]
        out += ["", RULE, f"[{mark}] {name}", RULE, text, ""]
    notices = "\n".join(out) + "\n"
    for path in ["THIRD-PARTY-NOTICES.txt", "packaging/release/THIRD-PARTY-NOTICES.txt"]:
        (ROOT / path).write_text(notices, encoding="utf-8", newline="\n")
    print(f"{len(lines)} libraries, {len(texts)} licence texts")


if __name__ == "__main__":
    main()
