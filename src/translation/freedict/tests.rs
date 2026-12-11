use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::AtomicBool,
    time::{SystemTime, UNIX_EPOCH},
};

use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-freedict-{name}-{unique}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn encode_dictd_b64(mut value: usize) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    if value == 0 {
        return "A".to_owned();
    }
    let mut digits = Vec::new();
    while value > 0 {
        digits.push(ALPHABET[value % 64] as char);
        value /= 64;
    }
    digits.into_iter().rev().collect()
}

fn build_dictd_fixture(entries: &[(&str, &str)]) -> (String, Vec<u8>) {
    let mut index = String::new();
    let mut dict = Vec::new();
    for &(word, definition) in entries {
        let offset = dict.len();
        dict.extend_from_slice(definition.as_bytes());
        let len = definition.len();
        index.push_str(&format!(
            "{word}\t{}\t{}\n",
            encode_dictd_b64(offset),
            encode_dictd_b64(len)
        ));
    }
    (index, dict)
}

fn sample_entry(source: Language, target: Language, version: &str) -> CatalogEntry {
    let pair = LanguagePair::new(source, target);
    CatalogEntry {
        pair,
        freedict_name: pair.file_stem(),
        version: version.to_owned(),
        download_url: format!("https://download.freedict.org/{}.tar.xz", pair.file_stem()),
        size_bytes: Some(1024),
        headwords: Some(2),
    }
}

#[test]
fn freedict_provider_metadata() {
    assert!(FREEDICT_PROVIDER.icon().is_none());
    assert_eq!(FREEDICT_PROVIDER.id(), ProviderId("freedict"));
    assert_eq!(FREEDICT_PROVIDER.name(), "FreeDict");
    assert!(!FREEDICT_PROVIDER.default_enabled());
}

#[test]
fn decode_dictd_b64_parses_offsets_and_rejects_invalid() {
    assert_eq!(decode_dictd_b64("A"), Some(0));
    assert_eq!(decode_dictd_b64("B"), Some(1));
    assert_eq!(decode_dictd_b64("BA"), Some(64));
    assert_eq!(decode_dictd_b64("1a"), Some(53 * 64 + 26));
    assert_eq!(decode_dictd_b64(""), None);
    assert_eq!(decode_dictd_b64("A="), None);
}

#[test]
fn parse_catalog_json_extracts_dictd_releases_and_chinese_aliases() {
    let json = br#"[
        {"software": "freedict-database"},
        {
            "name": "eng-deu",
            "edition": "1.9",
            "headwords": "140000",
            "releases": [
                {"platform": "slob", "URL": "https://example.test/eng-deu.slob"},
                {"platform": "dictd", "version": "1.9.1", "size": "5242880", "URL": "https://example.test/eng-deu.tar.xz"}
            ]
        },
        {
            "name": "eng-cmn",
            "headwords": 500,
            "releases": [
                {"platform": "dictd", "version": "0.1", "size": 1000, "URL": "https://example.test/eng-cmn.tar.xz"}
            ]
        },
        {
            "name": "eng-zho",
            "headwords": 2000,
            "releases": [
                {"platform": "dictd", "version": "0.2", "size": 4000, "URL": "https://example.test/eng-zho.tar.xz"}
            ]
        },
        {
            "name": "fra-deu",
            "headwords": 1000,
            "releases": [
                {"platform": "slob", "URL": "https://example.test/fra-deu.slob"}
            ]
        },
        {
            "name": "eng-spa",
            "headwords": 1000,
            "releases": [
                {"platform": "dictd", "URL": "https://example.test/eng-spa.tar.xz"}
            ]
        }
    ]"#;

    let catalog = parse_catalog_json(json).unwrap();
    let eng_deu = catalog
        .get(LanguagePair::new(Language::English, Language::German))
        .unwrap();
    assert_eq!(eng_deu.version, "1.9.1");
    assert_eq!(eng_deu.size_bytes, Some(5_242_880));
    assert_eq!(eng_deu.headwords, Some(140_000));
    assert_eq!(eng_deu.download_url, "https://example.test/eng-deu.tar.xz");

    // Prefers the entry with more headwords when aliases map to the same LanguagePair.
    let eng_zho = catalog
        .get(LanguagePair::new(Language::English, Language::Chinese))
        .unwrap();
    assert_eq!(eng_zho.freedict_name, "eng-zho");
    assert_eq!(eng_zho.version, "0.2");

    // Skips pairs without dictd releases or outside supported languages.
    assert!(
        catalog
            .get(LanguagePair::new(Language::French, Language::German))
            .is_none()
    );
    assert!(!catalog.is_empty());
}

#[test]
fn import_dictd_data_and_translate_explicit_and_unicode_case() {
    let dir = temp_dir("import");
    let pair = LanguagePair::new(Language::German, Language::English);
    let entry = sample_entry(Language::German, Language::English, "1.9");
    let (index, dict) = build_dictd_fixture(&[
        ("00-database-short", "FreeDict German-English\n"),
        ("Über", "Über /ˈyːbɐ/\n1. over, above\n"),
        ("Hallo", "Hallo\nhello\n"),
    ]);

    let db_path = pair.db_path(&dir);
    import_dictd_data(&index, &dict, &db_path, &entry, &AtomicBool::new(false)).unwrap();

    let installed = installed_dictionary(&dir, pair).unwrap();
    assert_eq!(installed.version.as_deref(), Some("1.9"));
    assert_eq!(installed.headwords, Some(2));
    assert!(installed.size_bytes > 0);

    let backend = FreeDictBackend::new(dir.clone());
    let unicode = backend
        .translate("  \"über!\" ", Some(Language::German), Language::English)
        .unwrap();
    assert_eq!(unicode.text, "Über /ˈyːbɐ/\n1. over, above");

    // Metadata pseudo-entry is skipped.
    let meta_err = backend
        .translate(
            "00-database-short",
            Some(Language::German),
            Language::English,
        )
        .err()
        .unwrap();
    assert!(!meta_err.is_configuration());

    // Same source and target language returns runtime error.
    let same_err = backend
        .translate("Hallo", Some(Language::German), Language::German)
        .err()
        .unwrap();
    assert!(!same_err.is_configuration());

    delete_dictionary(&dir, pair).unwrap();
    assert!(installed_dictionary(&dir, pair).is_none());
    delete_dictionary(&dir, pair).unwrap();

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn import_dictd_archive_extracts_tar_xz_with_dict_dz() {
    let dir = temp_dir("archive");
    let staging = dir.join("staging").join("eng-fra");
    fs::create_dir_all(&staging).unwrap();

    let (index, dict) = build_dictd_fixture(&[("hello", "hello /həˈloʊ/\nbonjour\n")]);
    fs::write(staging.join("eng-fra.index"), index).unwrap();
    let plain_dict = staging.join("eng-fra.dict");
    fs::write(&plain_dict, dict).unwrap();

    // Compress .dict into .dict.dz (dictzip is gzip-compatible).
    let status = Command::new("gzip")
        .args(["-c"])
        .arg(&plain_dict)
        .output()
        .unwrap();
    assert!(status.status.success());
    fs::write(staging.join("eng-fra.dict.dz"), status.stdout).unwrap();
    fs::remove_file(&plain_dict).unwrap();

    let archive_path = dir.join("freedict-eng-fra.tar.xz");
    let tar_status = Command::new("tar")
        .args(["-cJf"])
        .arg(&archive_path)
        .arg("-C")
        .arg(dir.join("staging"))
        .arg("eng-fra")
        .status()
        .unwrap();
    assert!(tar_status.success());

    let pair = LanguagePair::new(Language::English, Language::French);
    let entry = sample_entry(Language::English, Language::French, "0.2.0");
    let target_db = pair.db_path(&dir);
    let mut saw_importing = false;
    import_dictd_archive(
        &archive_path,
        &target_db,
        &entry,
        &AtomicBool::new(false),
        &mut |stage| {
            if stage == DownloadStage::Importing {
                saw_importing = true;
            }
        },
    )
    .unwrap();
    assert!(saw_importing);

    let backend = FreeDictBackend::new(dir.clone());
    let translated = backend
        .translate("hello", Some(Language::English), Language::French)
        .unwrap();
    assert_eq!(translated.text, "hello /həˈloʊ/\nbonjour");

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn missing_database_returns_configuration_or_runtime_based_on_catalog() {
    let dir = temp_dir("missing-catalog");
    let backend = FreeDictBackend::new(dir.clone());

    // Without cached catalog, missing database is a configuration error.
    let err = backend
        .translate("hello", Some(Language::English), Language::French)
        .err()
        .unwrap();
    assert!(err.is_configuration());

    // Write cached catalog containing only eng-fra.
    fs::write(
        catalog_cache_path(&dir),
        br#"[{
            "name": "eng-fra",
            "releases": [{"platform": "dictd", "version": "0.1", "URL": "https://example.test/eng-fra.tar.xz"}]
        }]"#,
    )
    .unwrap();

    // Supported by FreeDict but not downloaded -> configuration error.
    let missing_supported = backend
        .translate("hello", Some(Language::English), Language::French)
        .err()
        .unwrap();
    assert!(missing_supported.is_configuration());

    // Not offered by FreeDict -> runtime error.
    let unsupported = backend
        .translate("안녕", Some(Language::Korean), Language::French)
        .err()
        .unwrap();
    assert!(!unsupported.is_configuration());

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn auto_source_language_uses_script_priority_across_downloaded_dictionaries() {
    let dir = temp_dir("auto");

    let (eng_index, eng_dict) = build_dictd_fixture(&[("hello", "hello\n你好\n")]);
    let eng_entry = sample_entry(Language::English, Language::Chinese, "0.1");
    import_dictd_data(
        &eng_index,
        &eng_dict,
        &eng_entry.pair.db_path(&dir),
        &eng_entry,
        &AtomicBool::new(false),
    )
    .unwrap();

    let (jpn_index, jpn_dict) = build_dictd_fixture(&[("こんにちは", "こんにちは\n你好\n")]);
    let jpn_entry = sample_entry(Language::Japanese, Language::Chinese, "0.1");
    import_dictd_data(
        &jpn_index,
        &jpn_dict,
        &jpn_entry.pair.db_path(&dir),
        &jpn_entry,
        &AtomicBool::new(false),
    )
    .unwrap();

    let backend = FreeDictBackend::new(dir.clone());

    let from_en = backend.translate("hello", None, Language::Chinese).unwrap();
    assert_eq!(from_en.text, "hello\n你好");

    let from_ja = backend
        .translate("こんにちは", None, Language::Chinese)
        .unwrap();
    assert_eq!(from_ja.text, "こんにちは\n你好");

    // Target with no downloaded dictionaries -> configuration error.
    let no_target_db = backend
        .translate("hello", None, Language::German)
        .err()
        .unwrap();
    assert!(no_target_db.is_configuration());

    let _ = fs::remove_dir_all(dir);
}
