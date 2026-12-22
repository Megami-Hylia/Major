"""Collects the licences of every Rust library in the two apps: python licenses.py > file"""
import json, pathlib, subprocess, sys
sys.stdout.reconfigure(encoding="utf-8", newline="\n")
used = set()
for package, target in (("major-desktop", "x86_64-pc-windows-msvc"), ("major-android", "aarch64-linux-android")):
    tree = subprocess.run(["cargo", "tree", "-p", package, "--target", target, "-e", "normal", "--prefix", "none", "-f", "{p}"],
                          capture_output=True, text=True, encoding="utf-8", check=True).stdout
    used |= {tuple(line.split()[:2]) for line in tree.splitlines() if line}
data = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1"], capture_output=True, check=True).stdout)
groups, packages = {}, sorted((p for p in data["packages"] if p["source"] and (p["name"], "v" + p["version"]) in used), key=lambda p: p["name"])
print("Librerie Rust incluse in Major per Windows e Android\n")
for p in packages:
    print(f'{p["name"]} {p["version"]} · {p["license"] or p["license_file"]} · {p["repository"] or ""}')
    folder = pathlib.Path(p["manifest_path"]).parent
    for file in sorted([*folder.glob("*"), *folder.glob("LICENSES/*Royalty*")]):
        if file.is_file() and file.name.upper().startswith(("LICEN", "COPYING", "NOTICE", "UNLICENSE")):
            groups.setdefault(file.read_text("utf-8", "replace").strip(), []).append(p["name"])
for text, names in groups.items():
    print("\n" + "=" * 78 + "\n" + ", ".join(sorted(set(names))) + "\n" + "=" * 78 + "\n\n" + text)
