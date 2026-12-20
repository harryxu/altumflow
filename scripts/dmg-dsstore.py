#!/usr/bin/env python3
"""Generate a macOS Finder .DS_Store for the Altumflow DMG installer window.

Writes the Buddy Allocator B-tree and HFS+ Alias v2 record directly without
invoking Finder or AppleScript, so DMG layout works deterministically in
headless CI environments as well as locally.
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import plistlib
import struct

# Seconds between the HFS+ epoch (1904-01-01) and the Unix epoch (1970-01-01).
MAC_EPOCH_OFFSET = 2082844800

# Layout geometry matching assets/macos/dmg-background.svg (660x472).
WINDOW_WIDTH = 660
WINDOW_HEIGHT = 472
TITLEBAR_HEIGHT = 28
WINDOW_ORIGIN_X = 200
WINDOW_ORIGIN_Y = 200
ICON_SIZE = 96
TEXT_SIZE = 13

DEFAULT_POSITIONS: dict[str, tuple[int, int]] = {
    "Altumflow.app": (178, 174),
    "Applications": (482, 174),
    "How to Open Altumflow.txt": (178, 354),
    # Place hidden support entries below the visible frame if hidden files are shown.
    ".background": (100, 620),
    ".VolumeIcon.icns": (220, 620),
    ".fseventsd": (340, 620),
}


def _mac_timestamp(unix_seconds: float) -> int:
    value = int(unix_seconds) + MAC_EPOCH_OFFSET
    return max(0, min(0xFFFFFFFF, value))


def _birthtime(st: os.stat_result) -> float:
    return getattr(st, "st_birthtime", st.st_mtime)


def _tlv(tag: int, payload: bytes) -> bytes:
    pad = b"\x00" if len(payload) % 2 else b""
    return struct.pack(">hH", tag, len(payload)) + payload + pad


def build_alias_v2(volume_root: Path, target: Path, volume_name: str) -> bytes:
    """Build a macOS Alias Manager v2 record pointing to `target` on `volume_root`."""
    volume_root = volume_root.resolve()
    target = target.resolve()
    rel = target.relative_to(volume_root)

    vol_stat = os.stat(volume_root)
    parent_stat = os.stat(target.parent)
    target_stat = os.stat(target)

    vol_bytes = volume_name.encode("mac_roman", errors="replace")[:27]
    file_bytes = target.name.encode("mac_roman", errors="replace")[:63]
    parent_bytes = target.parent.name.encode("mac_roman", errors="replace")

    cnid_path: list[int] = []
    cur = target.parent
    while cur != volume_root:
        cnid_path.append(os.stat(cur).st_ino & 0xFFFFFFFF)
        cur = cur.parent

    carbon_path = f"{volume_name}:{':'.join(rel.parts)}".encode(
        "mac_roman", errors="replace"
    )
    utf16_name = target.name.encode("utf-16-be")
    utf16_vol = volume_name.encode("utf-16-be")
    posix_rel = ("/" + "/".join(rel.parts)).encode("utf-8")
    posix_mount = f"/Volumes/{volume_name}".encode("utf-8")

    tlvs = bytearray()
    tlvs += _tlv(0, parent_bytes)
    if cnid_path:
        tlvs += _tlv(1, struct.pack(f">{len(cnid_path)}I", *cnid_path))
    tlvs += _tlv(2, carbon_path)
    tlvs += _tlv(14, struct.pack(">H", len(utf16_name) // 2) + utf16_name)
    tlvs += _tlv(15, struct.pack(">H", len(utf16_vol) // 2) + utf16_vol)
    tlvs += _tlv(18, posix_rel)
    tlvs += _tlv(19, posix_mount)
    tlvs += struct.pack(">hH", -1, 0)

    header_len = 150
    total_len = header_len + len(tlvs)

    header = struct.pack(
        ">4sHHHB27sI2sHIB63sII4s4shhIH10s",
        b"\x00\x00\x00\x00",  # app_info
        total_len,
        2,  # alias version 2
        0,  # kind: file
        len(vol_bytes),
        vol_bytes.ljust(27, b"\x00"),
        _mac_timestamp(_birthtime(vol_stat)),
        b"H+",  # HFS+ filesystem signature
        5,  # disk type: ejectable disk image / other
        parent_stat.st_ino & 0xFFFFFFFF,
        len(file_bytes),
        file_bytes.ljust(63, b"\x00"),
        target_stat.st_ino & 0xFFFFFFFF,
        _mac_timestamp(_birthtime(target_stat)),
        b"\x00\x00\x00\x00",  # file type
        b"\x00\x00\x00\x00",  # creator code
        -1,  # nlvl_from
        -1,  # nlvl_to
        0x00000D02,  # volume attributes
        0,  # volume fsid
        b"\x00" * 10,  # reserved
    )
    assert len(header) == header_len
    return header + bytes(tlvs)


def _encode_record(
    filename: str, struct_id: bytes, data_type: bytes, payload: bytes
) -> bytes:
    assert len(struct_id) == 4 and len(data_type) == 4
    encoded_name = filename.encode("utf-16-be")
    header = (
        struct.pack(">I", len(encoded_name) // 2) + encoded_name + struct_id + data_type
    )
    if data_type == b"blob":
        return header + struct.pack(">I", len(payload)) + payload
    if data_type in (b"long", b"type"):
        assert len(payload) == 4
        return header + payload
    raise ValueError(f"Unsupported DS_Store data type: {data_type!r}")


def build_ds_store(records: list[tuple[str, bytes, bytes, bytes]]) -> bytes:
    """Encode sorted DS_Store records into a valid single-leaf Buddy Allocator file."""
    sorted_records = sorted(
        records,
        key=lambda item: (item[0].lower().encode("utf-16-be"), item[1]),
    )

    leaf = bytearray(struct.pack(">II", 0, len(sorted_records)))
    for filename, struct_id, data_type, payload in sorted_records:
        leaf += _encode_record(filename, struct_id, data_type, payload)

    page_size = 0x1000
    if len(leaf) > page_size:
        raise ValueError(
            f"DS_Store leaf node overflow: {len(leaf)} bytes exceeds {page_size}"
        )
    leaf = leaf.ljust(page_size, b"\x00")

    # Buddy heap layout over [0x0000, 0x2000) (8192 bytes = 2^13):
    #   [0x0000, 0x0020)  32 B   Buddy allocator header
    #   [0x0020, 0x0040)  32 B   Block 1: DSDB superblock
    #   [0x0040, 0x0800)  free   Buddy blocks of sizes 2^6 .. 2^10
    #   [0x0800, 0x1000)  2048 B Block 0: Allocator root block
    #   [0x1000, 0x2000)  4096 B Block 2: B-tree leaf node
    heap_size = 0x2000
    root_offset = 0x0800
    root_size = 0x0800
    dsdb_offset = 0x0020
    leaf_offset = 0x1000

    dsdb = struct.pack(">IIIII", 2, 0, len(sorted_records), 1, page_size).ljust(
        32, b"\x00"
    )

    root = bytearray()
    root += struct.pack(">II", 3, 0)
    offsets = [0] * 256
    offsets[0] = root_offset | 11  # 2^11 = 2048
    offsets[1] = dsdb_offset | 5  # 2^5 = 32
    offsets[2] = leaf_offset | 12  # 2^12 = 4096
    root += struct.pack(">256I", *offsets)
    root += struct.pack(">IB4sI", 1, 4, b"DSDB", 1)

    free_blocks = {
        6: [0x0040],
        7: [0x0080],
        8: [0x0100],
        9: [0x0200],
        10: [0x0400],
    }
    for exp in range(32):
        entries = free_blocks.get(exp, [])
        root += struct.pack(">I", len(entries))
        for addr in entries:
            root += struct.pack(">I", addr)
    assert len(root) <= root_size
    root = root.ljust(root_size, b"\x00")

    heap = bytearray(heap_size)
    buddy_header = struct.pack(
        ">4sIII16s", b"Bud1", root_offset, root_size, root_offset, b"\x00" * 16
    )
    heap[0x0000:0x0020] = buddy_header
    heap[dsdb_offset : dsdb_offset + 32] = dsdb
    heap[root_offset : root_offset + root_size] = root
    heap[leaf_offset : leaf_offset + page_size] = leaf

    return struct.pack(">I", 1) + bytes(heap)


def build_dmg_records(
    alias_bytes: bytes,
    positions: dict[str, tuple[int, int]] | None = None,
    window_width: int = WINDOW_WIDTH,
    window_height: int = WINDOW_HEIGHT,
    icon_size: int = ICON_SIZE,
    text_size: int = TEXT_SIZE,
) -> list[tuple[str, bytes, bytes, bytes]]:
    """Construct the standard Finder Icon View records for the DMG root."""
    bounds = (
        f"{{{{{WINDOW_ORIGIN_X}, {WINDOW_ORIGIN_Y}}}, "
        f"{{{window_width}, {window_height + TITLEBAR_HEIGHT}}}}}"
    )
    bwsp = plistlib.dumps(
        {
            "ContainerShowSidebar": False,
            "ShowPathbar": False,
            "ShowSidebar": False,
            "ShowStatusBar": False,
            "ShowTabView": False,
            "ShowToolbar": False,
            "WindowBounds": bounds,
        },
        fmt=plistlib.FMT_BINARY,
    )

    icvp = plistlib.dumps(
        {
            "arrangeBy": "none",
            "backgroundColorBlue": 1.0,
            "backgroundColorGreen": 1.0,
            "backgroundColorRed": 1.0,
            "backgroundImageAlias": alias_bytes,
            "backgroundType": 2,
            "gridOffsetX": 0.0,
            "gridOffsetY": 0.0,
            "gridSpacing": 100.0,
            "iconSize": float(icon_size),
            "labelOnBottom": True,
            "showIconPreview": True,
            "showItemInfo": False,
            "textSize": float(text_size),
            "viewOptionsVersion": 1,
        },
        fmt=plistlib.FMT_BINARY,
    )

    records: list[tuple[str, bytes, bytes, bytes]] = [
        (".", b"bwsp", b"blob", bwsp),
        (".", b"icvp", b"blob", icvp),
        (".", b"vSrn", b"long", struct.pack(">I", 1)),
        (".", b"vstl", b"type", b"icnv"),
    ]

    for name, (x, y) in (positions or DEFAULT_POSITIONS).items():
        iloc = struct.pack(">II4s4s", x, y, b"\xff\xff\xff\xff", b"\xff\xff\x00\x00")
        records.append((name, b"Iloc", b"blob", iloc))

    return records


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--volume", required=True, type=Path, help="Mounted DMG volume path"
    )
    parser.add_argument(
        "--volume-name", required=True, help="Volume name as mounted in Finder"
    )
    parser.add_argument(
        "--background",
        required=True,
        type=Path,
        help="Background image path inside the mounted DMG volume",
    )
    parser.add_argument(
        "--output",
        type=Path,
        help="Destination .DS_Store path (defaults to <volume>/.DS_Store)",
    )
    args = parser.parse_args(argv)

    volume = args.volume.resolve()
    background = args.background.resolve()
    output = args.output or (volume / ".DS_Store")

    alias_bytes = build_alias_v2(volume, background, args.volume_name)
    records = build_dmg_records(alias_bytes)
    output.write_bytes(build_ds_store(records))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
