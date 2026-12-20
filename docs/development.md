# Building and development

## Build from source

Build with a current Rust toolchain:

```sh
cargo build --release --locked
./target/release/altumflow translate
```

Use `./target/release/altumflow` for CLI commands when the binary is outside your shell's `PATH`.

On Linux, Altumflow uses [GPUI Kit](https://gpui-kit.com/) with its Wayland backend. Building requires a Vulkan driver, Wayland, `libxkbcommon`, Fontconfig, and ALSA development headers. Run `scripts/package-linux-appimage.sh` to package an `.AppImage`.

On macOS (Apple Silicon), building requires the Xcode Command Line Tools (`swiftc` and the macOS SDK). Run `scripts/package-macos-app.sh` to assemble an ad-hoc signed `target/macos/Altumflow.app` bundle, or `scripts/package-macos-dmg.sh` to build the styled `.dmg` installer.

## Tests and diagnostics

Run the Rust test suite with the shared `target/tests` build directory so test artifacts stay separate from `cargo run`:

```sh
CARGO_TARGET_DIR=target/tests cargo test --locked
```

Set `ALTUMFLOW_TRACE=1` when starting Altumflow to log the time from handling a trigger to starting the popup render. This measures local latency prior to compositor presentation.

## Inspect release binary size

Run `python3 scripts/binary-size.py` from the repository root. It uses Python 3.9+ and the standard Rust build tools to relink the release executable with a temporary linker map, then writes `target/binary-size.html` and `target/binary-size.json`. Open `target/binary-size.html` in a browser to view the offline report, which includes a searchable treemap, section breakdowns, and a sortable table.

To compare two builds, keep the first JSON snapshot and write the new report to a different path:

```sh
python3 scripts/binary-size.py --compare target/binary-size.json -o target/changes.html
```

For an existing build, pass `--binary PATH --map PATH` with the executable and linker map from the same link step. Supported formats are 64-bit Mach-O with Apple's linker and little-endian ELF64 with LLD or GNU ld. Compare builds from the same platform and architecture. The total matches the executable's file size. Per-crate numbers are estimates because LTO can move or merge code across crates, and crates with the same name share one entry.

## Developer guides

- [Adding a translation provider](translation.md)
- [Adding a speech provider](speech.md)
- [macOS acceptance checklist](macos-acceptance.md)
- [App updates and release signing](updates.md)
