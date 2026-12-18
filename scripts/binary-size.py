#!/usr/bin/env python3
"""Measure Altumflow's release executable and write an offline treemap and JSON snapshot."""

import argparse
import base64
from bisect import bisect_right
from collections import Counter, defaultdict
from functools import lru_cache
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
TEMPLATE = Path(__file__).resolve().with_suffix(".html")
MIB = 1024 * 1024


def build(folder):
    if sys.platform not in ("darwin", "linux"):
        raise ValueError("Building a size report requires macOS or Linux")
    # A unique argument forces Cargo to relink even if a previous map was deleted.
    link_map = Path(folder) / "altumflow.map"
    flag = "-map" if sys.platform == "darwin" else "-Map"
    command = [
        os.environ.get("CARGO", "cargo"), "rustc", "--locked", "--release",
        "--bin", "altumflow", "--message-format=json-render-diagnostics", "--",
        "-C", f"link-arg=-Wl,{flag}", "-C", f"link-arg=-Wl,{link_map}",
    ]
    result = subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True)
    for line in result.stdout.splitlines():
        item = json.loads(line)
        if item.get("executable") and item["target"]["name"] == "altumflow":
            return Path(item["executable"]), link_map
    raise ValueError("Cargo did not report an altumflow executable")


def mach_sections(data):
    cpu, _, _, count = struct.unpack_from("<4I", data, 4)
    sections = []
    pos = 32
    for _ in range(count):
        cmd, length = struct.unpack_from("<II", data, pos)
        if cmd == 0x19:  # LC_SEGMENT_64
            nsects, = struct.unpack_from("<I", data, pos + 64)
            for i in range(nsects):
                name, addr, size, offset, flags = struct.unpack_from(
                    "<16s16xQQI12xI", data, pos + 72 + 80 * i
                )
                # Zero-fill sections have virtual addresses but no file contents.
                if offset and size and flags & 0xff not in (1, 12, 18):
                    sections.append((addr, size, name.rstrip(b"\0").decode(), offset))
        pos += length
    return {0x100000c: "arm64", 0x1000007: "x86_64"}.get(cpu, str(cpu)), sections


def elf_sections(data):
    machine, = struct.unpack_from("<H", data, 18)
    table, = struct.unpack_from("<Q", data, 40)
    stride, count, names = struct.unpack_from("<HHH", data, 58)
    strings, = struct.unpack_from("<Q", data, table + names * stride + 24)
    sections = []
    for i in range(count):
        name, kind, flags, addr, offset, size = struct.unpack_from("<IIQQQQ", data, table + i * stride)
        if flags & 2 and kind != 8 and size:  # SHF_ALLOC, excluding SHT_NOBITS
            label = data[strings + name:data.index(b"\0", strings + name)].decode()
            sections.append((addr, size, label, offset))
    return {183: "arm64", 62: "x86_64"}.get(machine, str(machine)), sections


@lru_cache(maxsize=4096)
def owner(path):
    # ThinLTO prefixes dependency objects with the output crate name.
    original = filename = Path(path).name
    if path in ("linker synthesized", "<internal>"):
        return "Linker", "Synthesized"
    if filename.endswith(".tbd"):
        return "Linker", "Dynamic library imports"
    if ".a(" in filename:
        return "Native", filename.partition(".a(")[0].removeprefix("lib")
    archive, _, member = filename.partition(".rlib(")
    if member and ".rcgu.o" not in member and ".rmeta" not in member:
        name = re.sub(r"-[0-9a-f]{16}$", "", archive.removeprefix("lib"))
        if name == "altumflow" and member.startswith(("macos-", "macos_translation-")):
            return "Native", "macOS Swift bridge"
        return "Native", name
    if member:
        filename = archive.removeprefix("lib")
    else:
        filename = re.sub(r"^altumflow(?:-[0-9a-f]{16})?\.", "", filename)
    match = re.match(r"(\w+)-[0-9a-f]{16}(?:\.|$)", filename)
    if match:
        name = match[1]
        if name != "altumflow":
            return "Rust", name
    if original.startswith(("altumflow.", "altumflow-")):
        return "App", "altumflow"
    if filename.endswith(".o"):
        return "Native", filename[:-2]
    return "Linker", "Unidentified objects"


def apple_entries(lines, text):
    objects = {}
    found_text = False
    for line in lines:
        if line.startswith("# Dead Stripped Symbols"):
            break
        if line.startswith("["):
            index, path = line[1:].split("]", 1)
            objects[int(index)] = owner(path.strip())
        elif line.startswith("0x"):
            addr, size, rest = line.split(None, 2)
            if rest.startswith("["):
                index = int(rest[1:rest.index("]")])
                yield int(addr, 16), int(size, 16), objects[index]
            elif rest.split() == ["__TEXT", "__text"]:
                check_text(text, addr, size)
                found_text = True
    if not found_text:
        raise ValueError("Expected an Apple link map with a __text section")


def check_text(text, addr, size):
    if text != (int(addr, 16), int(size, 16)):
        raise ValueError("Link map and executable have different text sections")


def linux_entries(lines, text):
    # LLD lists output sections, input sections, then nested symbols. Count inputs once.
    lld = re.compile(r"^\s*([\da-f]+)\s+[\da-f]+\s+([\da-f]+)\s+\d+\s+(.+)$", re.I)
    gnu = re.compile(r"^ (?:\.\S+\s+|\s+)(0x\w+)\s+(0x\w+)\s+(.+\.(?:o|a\(.*\)|rlib\(.*\)))$")
    in_map = found_text = False
    for line in lines:
        if line.startswith("Linker script and memory map"):
            in_map = True
        if in_map:
            if line.startswith(".text "):
                _, addr, size, *_ = line.split()
                check_text(text, addr, size)
                found_text = True
            if m := gnu.match(line):
                yield int(m[1], 16), int(m[2], 16), owner(m[3])
        elif m := lld.match(line):
            if m[3] == ".text":
                check_text(text, m[1], m[2])
                found_text = True
            path, sep, _ = m[3].rpartition(":(")
            if sep and m[3].endswith(")"):
                yield int(m[1], 16), int(m[2], 16), owner(path)
    if not found_text:
        raise ValueError("Expected an LLD or GNU ld map with a .text section")


def project_assets():
    assets = defaultdict(dict)
    paths = [*(ROOT / "assets").glob("*.svg"), *(ROOT / "assets").glob("*.argb"),
             *(ROOT / "assets/themes").glob("*.json"),
             *(ROOT / "src/translation/providers").glob("*/icon.svg")]
    for path in sorted(paths):
        content = path.read_bytes()
        label = f"{path.parent.name}/icon.svg" if path.name == "icon.svg" else path.name
        assets[len(content)][content] = label
    return assets


def measure(binary, link_map):
    data = binary.read_bytes()
    if data.startswith(b"\xcf\xfa\xed\xfe"):
        platform, parse, read = "macOS", mach_sections, apple_entries
    elif data.startswith(b"\x7fELF\x02\x01"):
        platform, parse, read = "Linux", elf_sections, linux_entries
    else:
        raise ValueError("Expected a thin 64-bit Mach-O or little-endian ELF64 executable")
    arch, sections = parse(data)
    sections.sort()
    starts = [addr for addr, *_ in sections]
    text = next(((a, n) for a, n, s, _ in sections if s in ("__text", ".text")), None)
    assets = project_assets()
    totals = defaultdict(Counter)
    # Clip to file-backed ranges and count aliases/overlapping symbols just once.
    covered = starts.copy()
    with link_map.open(encoding="utf-8", errors="replace") as stream:
        for addr, size, key in sorted(read(stream, text)):
            i = bisect_right(starts, addr) - 1
            if i < 0 or not size:
                continue
            start, length, section, offset = sections[i]
            end = min(addr + size, start + length)
            amount = end - max(addr, covered[i])
            if amount > 0:
                # Reassign only complete byte-for-byte matches, never add them twice.
                if amount == size and size in assets:
                    pos = offset + addr - start
                    if asset := assets[size].get(data[pos:pos + size]):
                        key = "Asset", asset
                totals[key][section] += amount
                covered[i] = end
    if not any(group != "Linker" for group, _ in totals):
        raise ValueError("No matching objects found. Check the map format and binary pair.")
    remaining = Counter()
    for _, size, section, _ in sections:
        remaining[section] += size
    for counts in totals.values():
        remaining.subtract(counts)
    if +remaining:
        totals["Linker", "Unattributed sections"] = +remaining
    overhead = len(data) - sum(size for _, size, _, _ in sections)
    if overhead < 0:
        raise ValueError("Invalid section sizes")
    if overhead:
        totals["Linker", "Headers, metadata & padding"]["Outside sections"] = overhead
    rows = [dict(name=name, group=group, size=sum(parts.values()), sections=dict(parts))
            for (group, name), parts in totals.items()]
    rows.sort(key=lambda row: -row["size"])
    return dict(version=1, binary=binary.name, platform=platform, arch=arch, size=len(data), rows=rows)


def compare(report, path):
    previous = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(previous, dict) or any(previous.get(k) != report[k] for k in ("version", "platform", "arch")):
        raise ValueError("Use a binary-size JSON snapshot for the same platform and architecture")
    old = {(r["group"], r["name"]): r["size"] for r in previous["rows"]}
    if sum(old.values()) != previous["size"]:
        raise ValueError("Baseline does not match its total file size")
    report["baseline"] = previous["size"]
    for row in report["rows"]:
        row["delta"] = row["size"] - old.pop((row["group"], row["name"]), 0)
    for (group, name), size in old.items():
        if size:
            report["rows"].append(dict(name=name, group=group, size=0, sections={}, delta=-size))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("-o", "--output", type=Path, default=TARGET / "binary-size.html",
                        help="HTML path, also writes a sibling .json (default target/binary-size.html)")
    parser.add_argument("--compare", type=Path, help="compare with a previous JSON snapshot")
    parser.add_argument("--binary", type=Path, help="existing executable, requires --map")
    parser.add_argument("--map", type=Path, help="matching linker map, skips Cargo with --binary")
    args = parser.parse_args()
    if bool(args.binary) != bool(args.map):
        parser.error("Supply --binary and --map together")
    html = args.output.resolve()
    snapshot = html.with_suffix(".json")
    if html.suffix != ".html":
        parser.error("--output must end in .html")
    if any(p and p.resolve() in (html, snapshot) for p in (TEMPLATE, args.binary, args.map, args.compare)):
        parser.error("Choose a different --output to avoid overwriting an input")
    try:
        if args.binary:
            report = measure(args.binary, args.map)
        else:
            TARGET.mkdir(exist_ok=True)
            with TemporaryDirectory(dir=TARGET) as folder:
                report = measure(*build(folder))
        if args.compare:
            compare(report, args.compare)
        template = TEMPLATE.read_text(encoding="utf-8")
        logo = base64.b64encode((ROOT / "assets/Icon.svg").read_bytes()).decode("ascii")
        template = template.replace("LOGO_DATA", logo)
        payload = json.dumps(report, ensure_ascii=True)
        html.parent.mkdir(parents=True, exist_ok=True)
        html.write_text(template.replace("/*REPORT*/", payload.replace("<", r"\u003c")), encoding="utf-8")
        snapshot.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        print(f"{report['binary']} · {report['platform']} {report['arch']} · {report['size']/MIB:.2f} MiB")
        for row in report["rows"][:15]:
            print(f"{row['size']/MIB:8.3f} MiB  {row['size']/report['size']:6.1%}  {row['group']:7} {row['name']}")
        print(f"HTML  {html}\nJSON  {snapshot}")
    except (OSError, ValueError, struct.error, IndexError, KeyError, TypeError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f"binary-size: {exc}\n")


if __name__ == "__main__":
    main()
