use std::{env, path::PathBuf, process::Command};

const TRANSLATION_BRIDGE: &str =
    "src/translation/providers/macos_translation/macos_translation.swift";

const SPEECH_BRIDGE: &str = "src/speech/providers/macos/macos.swift";

fn main() {
    let os = env::var("CARGO_CFG_TARGET_OS").expect("CARGO_CFG_TARGET_OS not set");
    let arch = env::var("CARGO_CFG_TARGET_ARCH").expect("CARGO_CFG_TARGET_ARCH not set");
    println!("cargo:rustc-check-cfg=cfg(native_piper)");
    let native_piper = match (os.as_str(), arch.as_str()) {
        ("linux", "x86_64") | ("macos", "aarch64") => true,
        ("linux", "aarch64") => {
            // Keep Python available until the first verified ARM64 release is pinned.
            println!("cargo:rerun-if-changed=src/speech/providers/piper");
            PathBuf::from("src/speech/providers/piper/package_linux_aarch64.rs").is_file()
        }
        _ => false,
    };
    if native_piper {
        println!("cargo:rustc-cfg=native_piper");
    }

    println!("cargo:rerun-if-changed={TRANSLATION_BRIDGE}");
    println!("cargo:rerun-if-changed={SPEECH_BRIDGE}");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");

    if os != "macos" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let arch = match arch.as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        other => panic!("Unsupported macOS architecture for Swift bridge: {other}"),
    };
    let deployment_target =
        env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "13.0".to_owned());
    let target_triple = format!("{arch}-apple-macos{deployment_target}");

    let sdk_output = Command::new("xcrun")
        .args(["--show-sdk-path"])
        .output()
        .expect("failed to invoke xcrun --show-sdk-path");
    assert!(
        sdk_output.status.success(),
        "xcrun --show-sdk-path failed: {}",
        String::from_utf8_lossy(&sdk_output.stderr)
    );
    let sdk_path = String::from_utf8(sdk_output.stdout)
        .expect("SDK path is not valid UTF-8")
        .trim()
        .to_owned();

    let module_cache = out_dir.join("swift-module-cache");
    std::fs::create_dir_all(&module_cache).expect("failed to create Swift module cache directory");

    let lib_path = out_dir.join("libmacos_bridge.a");
    let mut cmd = Command::new("swiftc");
    cmd.args([
        "-emit-library",
        "-static",
        "-parse-as-library",
        "-module-name",
        "MacosBridge",
        "-target",
        &target_triple,
        "-sdk",
        &sdk_path,
        "-module-cache-path",
        module_cache
            .to_str()
            .expect("module cache path is not UTF-8"),
        "-o",
        lib_path.to_str().expect("library path is not UTF-8"),
        TRANSLATION_BRIDGE,
        SPEECH_BRIDGE,
    ]);
    if env::var("PROFILE").as_deref() == Ok("release") {
        cmd.arg("-O");
        // The Swift bridge links statically. Avoid shipping a large Mach-O export trie.
        println!("cargo:rustc-link-arg-bin=altumflow=-Wl,-no_exported_symbols");
    }

    let status = cmd
        .status()
        .expect("failed to invoke swiftc to compile macOS bridge");
    assert!(
        status.success(),
        "swiftc failed to compile the macOS bridge"
    );

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-search=native={sdk_path}/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=macos_bridge");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=NaturalLanguage");
    println!("cargo:rustc-link-lib=framework=AVFAudio");
    println!("cargo:rustc-link-arg=-Wl,-weak_framework,Translation");
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}
