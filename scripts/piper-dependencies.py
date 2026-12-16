"""Resolve upstream releases only during updates. Builds consume verified archives."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tomllib

LOCK = Path("scripts/piper-dependencies.toml")
CACHE = Path("target/piper-inputs")
REPOS = {"piper": "OHF-Voice/piper1-gpl", "espeak": "espeak-ng/espeak-ng",
         "jtalk": "tsukumijima/open_jtalk", "ort": "microsoft/onnxruntime"}
CURL = ["curl", "-q", "-fsSL", "--proto", "=https", "--retry", "3", "--connect-timeout", "20"]


def release(name):
    url = f"https://api.github.com/repos/{REPOS[name]}/releases/latest"
    # Local runs can use the public release pages without an API token.
    if not os.getenv("GH_TOKEN"):
        base = f"https://github.com/{REPOS[name]}/releases"
        location = subprocess.check_output(
            ["curl", "-q", "-fsSI", "-o", "/dev/null", "-w", "%{redirect_url}", f"{base}/latest"],
            text=True)
        rev = location.removeprefix(f"{base}/tag/")
        if not re.fullmatch(r"v?\d+(?:\.\d+)+", rev):
            sys.exit(f"Unexpected release URL: {location}")
        assets = []
        if name == "ort":
            html = subprocess.check_output([*CURL, f"{base}/expanded_assets/{rev}"], text=True)
            for filename, digest in re.findall(r'digest for ([^"]+)"[^>]*value="(sha256:[a-f0-9]{64})"', html):
                assets.append(dict(name=filename, digest=digest))
        return dict(tag_name=rev, assets=assets)
    data = json.loads(subprocess.check_output(["gh", "api", url]))
    if data["prerelease"] or not re.fullmatch(r"v?\d+(?:\.\d+)+", data["tag_name"]):
        sys.exit(f"Unexpected stable release for {name}")
    return data


def fetch(name, rev, key, expected, refresh):
    if not re.fullmatch(r"[a-zA-Z0-9._-]+", rev):
        sys.exit(f"Invalid revision for {name}")
    if name == "ort":
        asset = f"onnxruntime-{key}-{rev.removeprefix('v')}.tgz"
        url = f"https://github.com/{REPOS[name]}/releases/download/{rev}/{asset}"
    else:
        ref = rev if name == "jtalk" else f"refs/tags/{rev}"
        url = f"https://codeload.github.com/{REPOS[name]}/tar.gz/{ref}"
        asset = f"{name}-{rev}.tgz"
    path = CACHE / asset
    source = path
    if refresh or not path.exists():
        source = path.with_suffix(".part")
        subprocess.run([*CURL, "-o", source, url], check=True)
    with source.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if expected != digest and not (refresh and expected is None):
        sys.exit(f"SHA-256 mismatch for {asset}. Investigate before changing the pin.")
    if source != path:
        source.replace(path)
    return path, digest


def main(mode, *args):
    pins = tomllib.loads(LOCK.read_text())
    update = mode == "update"
    if mode not in ("update", "prepare"):
        sys.exit("Expected update or prepare")
    CACHE.mkdir(parents=True, exist_ok=True)
    lines = []
    for name in REPOS:
        old = pins[name]
        rev = old["revision"]
        if update:
            if name == "jtalk":
                with tarfile.open(piper) as archive:
                    entry = next(m for m in archive if m.name.endswith("/libpiper/CMakeLists.txt"))
                    cmake = archive.extractfile(entry).read().decode()
                rev = re.search(r"tsukumijima/open_jtalk\.git\s+(?:#[^\n]*\s+)*GIT_TAG\s+([a-f0-9]{40})", cmake)[1]
            else:
                upstream = release(name)
                rev = upstream["tag_name"]
        keys = ["sha256"]
        if name == "ort":
            keys = ["linux-x64", "linux-aarch64", "osx-arm64"] if update else [args[0]]
        new = {"revision": rev}
        for key in keys:
            expected = old[key] if rev == old["revision"] else None
            path, digest = fetch(name, rev, key, expected, update)
            if update and name == "ort":
                asset = next(a for a in upstream["assets"] if a["name"] == path.name)
                if asset.get("digest") != f"sha256:{digest}":
                    sys.exit(f"Unverified upstream asset: {path.name}")
            if name == "piper":
                piper = path
            new[key] = digest
            if not update:
                work = Path(args[1])
                (work / name).mkdir()
                subprocess.run(["tar", "xzf", path, "--strip-components=1", "-C", work / name], check=True)
                (work / f"{name}.version").write_text(f"{name} {rev} {digest}\n")
        lines.append(f"[{name}]\n" + "".join(f'{k} = "{v}"\n' for k, v in new.items()))
    if update:
        LOCK.write_text("\n".join(lines))
    else:
        print(pins["piper"]["revision"].removeprefix("v"))


if __name__ == "__main__":
    main(*sys.argv[1:])
