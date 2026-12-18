"""Validate a stable app tag and assemble the files for a single release."""

import hashlib
import json
from pathlib import Path
import re
import sys
import tomllib


def manifest(directory, version):
    packages = {
        "linux-x86_64": f"Altumflow-{version}-x86_64.AppImage",
        "linux-aarch64": f"Altumflow-{version}-aarch64.AppImage",
        "macos-aarch64": f"Altumflow-{version}-aarch64.dmg",
    }
    if {path.name for path in directory.iterdir()} != set(packages.values()):
        raise SystemExit("Expected exactly two AppImages and one Apple Silicon DMG")
    platforms = {}
    checksums = []
    for platform, name in packages.items():
        path = directory / name
        size = path.stat().st_size
        if not 0 < size <= 512 * 1024 * 1024:
            raise SystemExit(f"Invalid package size for {name}")
        with path.open("rb") as file:
            digest = hashlib.file_digest(file, "sha256").hexdigest()
        platforms[platform] = {"file": name, "size": size, "sha256": digest}
        checksums.append(f"{digest}  {name}\n")
    data = {"schema": 1, "version": version, "platforms": platforms}
    (directory / "latest.json").write_text(json.dumps(data, indent=2) + "\n")
    (directory / "SHA256SUMS").write_text("".join(checksums))


if __name__ == "__main__":
    version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
    if not re.fullmatch(r"(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*)){2}", version):
        raise SystemExit("Expected a stable X.Y.Z app version")
    if sys.argv[1] and sys.argv[1] != f"v{version}":
        raise SystemExit(f"Expected tag v{version} to match Cargo.toml")
    if len(sys.argv) == 3:
        manifest(Path(sys.argv[2]), version)
    print(version)
