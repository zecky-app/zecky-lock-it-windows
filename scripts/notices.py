#!/usr/bin/env python3
"""Writes packaging/THIRD-PARTY-NOTICES.txt: every Rust crate in the programs
Lock it for Windows ships, with its license text (audit WP6-07, as Lock it Mac
4563320).

The crates come from the Cargo.lock of each program, resolved for Windows
(x86_64-pc-windows-gnu), following normal dependencies only: build tools,
test crates and proc-macros do not end up in the programs. The texts come from
the license files each crate publishes; a crate without one gets the standard
text of its license from scripts/licenses/. Identical texts are printed once.

    python3 scripts/notices.py --zakura DIR --zaino DIR --arti DIR

DIR is the source each node program was built from (Zakura 1.10.2, Zaino
0.12.0 with zaino-patches/, the arti 2.9.0 crate). Needs cargo; with
--locked, cargo only fetches the crates the Cargo.lock files name. Do not edit the output by hand: change
packaging/notices-head.txt or this script, and run it again."""

import argparse
import json
import os
import re
import subprocess
import sys
import textwrap

HERE = os.path.dirname(os.path.abspath(__file__))
APP = os.path.dirname(HERE)
TARGET = "x86_64-pc-windows-gnu"
LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|notice|unlicense)([-._].*)?$", re.I)


def metadata(manifest, features):
    cmd = ["cargo", "metadata", "--locked", "--format-version", "1",
           "--filter-platform", TARGET, "--manifest-path", manifest]
    if features:
        cmd += ["--features", features]
    return json.loads(subprocess.run(cmd, check=True, capture_output=True, text=True).stdout)


def shipped(meta, root_name, with_root=False):
    """Crates linked into `root_name`: its normal dependencies, transitively,
    without proc-macros (they run at build time only) and without the
    program's own workspace."""
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    roots = [i for i, p in packages.items() if p["name"] == root_name and p["source"] is None]
    if not roots:
        sys.exit(f"{root_name} is not in {meta['workspace_root']}")
    seen, stack = set(), [roots[0]]
    while stack:
        current = stack.pop()
        if current in seen:
            continue
        seen.add(current)
        for dep in nodes[current]["deps"]:
            if not any(kind["kind"] is None for kind in dep["dep_kinds"]):
                continue
            package = packages[dep["pkg"]]
            if any("proc-macro" in target["kind"] for target in package["targets"]):
                continue
            stack.append(dep["pkg"])
    return [packages[i] for i in seen if packages[i]["source"] is not None or (with_root and i == roots[0])]


def spdx_ids(expression):
    return [part for part in re.split(r"[\s()/,]+|\bOR\b|\bAND\b|\bWITH\b", expression or "") if part and part not in ("OR", "AND", "WITH")]


def texts_of(package):
    """(file name, text) for each license file the crate publishes; else the
    standard texts of its licenses."""
    folder = os.path.dirname(package["manifest_path"])
    names = sorted(f for f in os.listdir(folder) if LICENSE_FILE.match(f) and os.path.isfile(os.path.join(folder, f)))
    if package.get("license_file"):
        named = os.path.normpath(os.path.join(folder, package["license_file"]))
        if os.path.isfile(named) and os.path.basename(named) not in names:
            names.append(os.path.relpath(named, folder))
    found = []
    for name in names:
        with open(os.path.join(folder, name), encoding="utf-8", errors="replace") as f:
            found.append((name, f.read().strip()))
    if found:
        return found
    standard = []
    for spdx in spdx_ids(package.get("license")):
        path = os.path.join(HERE, "licenses", f"{spdx}.txt")
        if not os.path.isfile(path):
            sys.exit(f"{package['name']} {package['version']} publishes no license file, and scripts/licenses/{spdx}.txt is missing")
        with open(path, encoding="utf-8") as f:
            text = f.read().strip()
        holders = ", ".join(package.get("authors") or []) or f"the {package['name']} authors"
        standard.append((f"{spdx} (standard text; the crate publishes no license file)", text.replace("<copyright holders>", holders)))
    return standard


def other_texts(args):
    """The programs' own licenses, and what the window ships besides crates."""
    zakura = sorted(f for f in os.listdir(args.zakura) if LICENSE_FILE.match(f))
    zaino = sorted(f for f in os.listdir(args.zaino) if LICENSE_FILE.match(f))
    if not (zakura and zaino):
        sys.exit("a node program's own license file is missing")
    return (
        [(f"Zakura 1.10.2 (zakurad.exe): {name}", os.path.join(args.zakura, name)) for name in zakura]
        + [(f"Zaino 0.12.0 (zainod.exe): {name}", os.path.join(args.zaino, name)) for name in zaino]
        + [
            ("Apache License 2.0 (ZXing-C++, and every component above under Apache-2.0)", os.path.join(HERE, "licenses", "Apache-2.0.txt")),
            ("jsQR 1.4.0 (QR codes in the window)", os.path.join(APP, "ui", "vendor", "jsQR-LICENSE.txt")),
            ("zxing-wasm 2.2.4 with ZXing-C++ (QR codes in the window)", os.path.join(APP, "ui", "vendor", "zxing-wasm-LICENSE.txt")),
            ("Inter font", os.path.join(APP, "ui", "fonts", "Inter-OFL.txt")),
            ("Newsreader font", os.path.join(APP, "ui", "fonts", "Newsreader-OFL.txt")),
        ]
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--zakura", required=True)
    parser.add_argument("--zaino", required=True)
    parser.add_argument("--arti", required=True)
    parser.add_argument("--out", default=os.path.join(APP, "packaging", "THIRD-PARTY-NOTICES.txt"))
    args = parser.parse_args()

    programs = [
        ("Lock it", os.path.join(APP, "Cargo.toml"), "zecky-lock-it", None),
        ("zakurad", os.path.join(args.zakura, "Cargo.toml"), "zakura", "zakura/sprout"),
        ("zainod", os.path.join(args.zaino, "Cargo.toml"), "zainod", None),
        ("arti", os.path.join(args.arti, "Cargo.toml"), "arti", "onion-service-cli-extra,onion-service-service,static-sqlite"),
    ]
    crates = {}
    for program, manifest, root, features in programs:
        # Arti is built from its crates.io package: the crate itself is listed too.
        for package in shipped(metadata(manifest, features), root, with_root=program == "arti"):
            key = (package["name"], package["version"])
            entry = crates.setdefault(key, {"package": package, "programs": []})
            if program not in entry["programs"]:
                entry["programs"].append(program)

    with open(os.path.join(APP, "packaging", "notices-head.txt"), encoding="utf-8") as f:
        head = f.read().strip()

    # Each distinct text once, with the crates it covers.
    by_text = {}
    for key in sorted(crates):
        for name, text in texts_of(crates[key]["package"]):
            normal = " ".join(text.split())
            group = by_text.setdefault(normal, {"text": text, "crates": []})
            group["crates"].append(f"{key[0]} {key[1]} ({name})")

    out = []
    out.append("THIRD-PARTY NOTICES\nZecky Lock it for Windows\n")
    out.append("Written by scripts/notices.py from the Cargo.lock files of the programs in this\n"
               "install. Lock it is licensed under the Apache License 2.0 (LICENSE-AND-DISCLAIMER.txt).\n")
    out.append("=" * 78 + "\nPART 1. COMPONENTS\n" + "=" * 78 + "\n\n" + head + "\n")
    out.append("=" * 78 + f"\nPART 2. RUST CRATES ({len(crates)})\n" + "=" * 78 + "\n")
    out.append("Crate, version, license, and the programs it is built into.\n")
    for key in sorted(crates):
        package = crates[key]["package"]
        out.append(f"{key[0]} {key[1]}  {package.get('license') or 'see its license file'}  [{', '.join(crates[key]['programs'])}]")
    out.append("\n" + "=" * 78 + f"\nPART 3. LICENSE TEXTS ({len(by_text)} distinct)\n" + "=" * 78)
    for group in sorted(by_text.values(), key=lambda g: g["crates"][0]):
        names = textwrap.fill("For: " + "; ".join(group["crates"]), width=78, break_on_hyphens=False)
        out.append("\n" + "-" * 78 + "\n" + names + "\n" + "-" * 78 + "\n\n" + group["text"])
    out.append("\n" + "=" * 78 + "\nPART 4. OTHER LICENSE TEXTS\n" + "=" * 78)
    for title, path in other_texts(args):
        with open(path, encoding="utf-8", errors="replace") as f:
            out.append("\n" + "-" * 78 + "\n" + title + "\n" + "-" * 78 + "\n\n" + f.read().strip())
    out.append("")
    with open(args.out, "w", encoding="utf-8") as f:
        f.write("\n".join(out))
    print(f"{args.out}: {len(crates)} crates, {len(by_text)} distinct license texts")


if __name__ == "__main__":
    main()
