#![cfg(not(feature = "skip-binary-size-tests"))]

use serde_json::Value;
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn command(dir: &Path, output: &str) -> Command {
    let mut cmd = Command::new("python3");
    cmd.arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/binary-size.py"))
        .current_dir(dir)
        .args(["--binary", "app", "--map", "app.map", "--output", output]);
    cmd
}

#[test]
fn size_report_counts_only_live_file_bytes_and_compares_snapshots() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    // Minimal arm64 Mach-O with a single 16-byte text section at file offset 184.
    let mut file = [0u8; 200];
    for (offset, word) in [
        (0, 0xfeed_facfu32),
        (4, 0x0100_000c),
        (16, 1),
        (20, 152),
        (32, 0x19),
        (36, 152),
        (96, 1),
        (136, 0x1000),
        (144, 16),
        (152, 184),
    ] {
        file[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }
    file[104..110].copy_from_slice(b"__text");
    fs::write(root.join("app"), file).unwrap();
    let map = "# Object files:
[  1] /build/altumflow.demo-abcd0123456789ef.demo.rcgu.o
[  2] /build/libcodec.a(codec.o)
# Sections:
0x1000 0x10 __TEXT __text
# Symbols:
0x1000 0x08 [  1] function
0x1000 0x08 [  1] alias
0x1008 0x06 [  2] codec
0x2000 0x30 [  1] zero_fill
# Dead Stripped Symbols:
0x100E 0x02 [  1] removed";
    fs::write(root.join("app.map"), map).unwrap();
    assert!(command(root, "before.html").status().unwrap().success());
    fs::write(root.join("app.map"), map.replace("0x06", "0x00")).unwrap();
    assert!(
        command(root, "after.html")
            .args(["--compare", "before.json"])
            .status()
            .unwrap()
            .success()
    );
    let report: Value =
        serde_json::from_slice(&fs::read(root.join("after.json")).unwrap()).unwrap();
    let rows = report["rows"].as_array().unwrap();
    let row = |name: &str| rows.iter().find(|r| r["name"] == name).unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| r["size"].as_u64().unwrap())
            .sum::<u64>(),
        200
    );
    assert_eq!(row("demo")["size"], 8);
    assert_eq!(row("codec")["delta"], -6);
    assert_eq!(row("Unattributed sections")["delta"], 6);
    let html = fs::read_to_string(root.join("after.html")).unwrap();
    assert!(html.contains(r#""baseline": 200"#));
    assert!(!html.contains("/*REPORT*/"));
    fs::write(
        root.join("app.map"),
        map.replace("0x10 __TEXT", "0x20 __TEXT"),
    )
    .unwrap();
    assert!(
        !command(root, "invalid.html")
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn elf_maps_count_input_sections_without_nested_symbols_or_bss() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    // ELF64 header, four 64-byte section headers, section names, and 16 text bytes.
    let mut file = [0u8; 352];
    file[..6].copy_from_slice(b"\x7fELF\x02\x01");
    file[18] = 62; // EM_X86_64
    file[40] = 64; // e_shoff
    file[58] = 64;
    file[60] = 4;
    file[62] = 3;
    for (offset, word) in [
        (128, 1u32),
        (132, 1),
        (136, 6),
        (144, 0x1000),
        (152, 336),
        (160, 16),
        (192, 7),
        (196, 8),
        (200, 3),
        (208, 0x2000),
        (224, 128),
        (260, 3),
        (280, 320),
        (288, 12),
    ] {
        file[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }
    file[320..332].copy_from_slice(b"\0.text\0.bss\0");
    fs::write(root.join("app"), file).unwrap();
    for map in [
        "1000 1000 10 1 .text
1000 1000 10 1         libdemo.a(code.o):(.text)
1000 1000  4 1                 function
2000 2000 80 1         libdemo.a(data.o):(.bss)",
        "Linker script and memory map
.text 0x1000 0x10
 .text 0x1000 0x10 libdemo.a(code.o)
 .bss 0x2000 0x80 libdemo.a(data.o)",
    ] {
        fs::write(root.join("app.map"), map).unwrap();
        let result = command(root, "report.html").output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: Value =
            serde_json::from_slice(&fs::read(root.join("report.json")).unwrap()).unwrap();
        assert_eq!(report["rows"][1]["name"], "demo");
        assert_eq!(report["rows"][1]["size"], 16);
    }
}
