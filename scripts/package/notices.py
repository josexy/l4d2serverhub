"""Collect notices from the locked target graph without embedding any local paths."""
import argparse
import collections
import json
from pathlib import Path
import re
import subprocess


def cargo(*args):
    return subprocess.check_output(["cargo", *args], encoding="utf-8")


def collect(target):
    # Build scripts and procedural macros run on the host even for a foreign target.
    host = next(s.split(": ", 1)[1] for s in cargo("-vV").splitlines() if s.startswith("host: "))
    metadata = json.loads(cargo("metadata", "--format-version=1", "--locked",
                                "--filter-platform", target, "--filter-platform", host))
    tree = cargo("tree", "-p", "desktop", "--locked", "--target", target,
                 "--prefix", "none", "-e", "normal,build", "--format", "{p}")
    # Cargo annotates proc-macro and duplicate nodes. Match the package portion only.
    nodes = {" ".join(item.split()[:2]) for item in tree.splitlines() if item.strip()}
    forbidden = re.compile(r"^(?:wry|webview2|webkit2gtk|nodejs)\b", re.I)
    blocked = sorted(node for node in nodes if forbidden.match(node))
    if blocked:
        raise SystemExit(f"Unexpected web runtime in {target}: {blocked}")
    for item in metadata["packages"]:
        name = item["name"] + " v" + item["version"]
        if name in nodes:
            nodes.remove(name)
            if item["source"]:
                yield name, item
    if nodes:
        raise SystemExit(f"Unresolved packages in {target}: {sorted(nodes)}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("output", type=Path)
    parser.add_argument("targets", nargs="+")
    args = parser.parse_args()
    packages = dict(pair for target in args.targets for pair in collect(target))
    texts = collections.defaultdict(list)
    lines = ["L4D2 Server Hub – dependency notices", "",
             "Cargo packages in the build and runtime graphs for " + ", ".join(args.targets), ""]
    for name, package in sorted(packages.items()):
        license_id = package["license"] or "See included license file"
        source = f"https://crates.io/crates/{package['name']}/{package['version']}"
        lines.append(f"{name}   {license_id}   {source}")
        root = Path(package["manifest_path"]).parent.resolve()
        files = {p for p in root.iterdir() if
                 p.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT"))}
        if package["license_file"]:
            files.add(root / package["license_file"])
        for file in sorted(files):
            # Check both discovered files and Cargo's license_file, including symlinks.
            path = file.resolve()
            if not path.is_relative_to(root) or not path.is_file():
                continue
            content = path.read_text(encoding="utf-8", errors="replace").strip()
            if content and "\0" not in content:
                texts[content].append(f"{name} ({file.name})")
    font = Path(__file__).resolve().parents[2] / "crates/desktop/assets/Geist-LICENSE.txt"
    texts[font.read_text(encoding="utf-8").strip()].append("Geist Latin (SIL OFL 1.1)")
    for text, names in texts.items():
        lines.extend(["", "-" * 72, *names, "", text])
    if not any(name.startswith("gpui-kit-assets v") and name.endswith("(LICENSE-LUCIDE)")
               for names in texts.values() for name in names):
        raise SystemExit("Missing gpui-kit-assets LICENSE-LUCIDE notice")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(packages)} packages, {len(texts)} distinct license or notice texts")


if __name__ == "__main__":
    main()
