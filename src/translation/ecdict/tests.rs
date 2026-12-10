use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::Connection;

use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-ecdict-{name}-{unique}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn create_fixture_db(dir: &std::path::Path) -> PathBuf {
    let db_path = dir.join("stardict.db");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "CREATE TABLE stardict (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            word VARCHAR(64) NOT NULL UNIQUE,
            sw VARCHAR(64) NOT NULL,
            phonetic VARCHAR(64),
            definition TEXT,
            translation TEXT,
            pos VARCHAR(16),
            collins INTEGER DEFAULT 0,
            oxford INTEGER DEFAULT 0,
            tag VARCHAR(64),
            bnc INTEGER DEFAULT NULL,
            frq INTEGER DEFAULT NULL,
            exchange TEXT,
            detail TEXT,
            audio TEXT
        );",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stardict (word, sw, phonetic, translation) VALUES (?1, ?2, ?3, ?4)",
        ("hello", "hello", "hə'ləʊ", "int. 喂；你好"),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stardict (word, sw, phonetic, translation) VALUES (?1, ?2, ?3, ?4)",
        ("C++", "c", "", "C++ 语言"),
    )
    .unwrap();
    db_path
}

#[test]
fn missing_database_returns_configuration_error() {
    let dir = temp_dir("missing");
    let backend = EcdictBackend::new(dir.join("stardict.db"));
    let err = backend
        .translate("hello", Some(Language::English), Language::Chinese)
        .err()
        .unwrap();
    assert!(err.is_configuration());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn non_chinese_target_returns_runtime_error() {
    let dir = temp_dir("target");
    let db_path = create_fixture_db(&dir);
    let backend = EcdictBackend::new(db_path);
    let err = backend
        .translate("hello", Some(Language::English), Language::Japanese)
        .err()
        .unwrap();
    assert!(!err.is_configuration());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn translates_trimmed_case_insensitive_word_with_phonetic() {
    let dir = temp_dir("lookup");
    let db_path = create_fixture_db(&dir);
    let backend = EcdictBackend::new(db_path);

    let result = backend
        .translate("  \"Hello!\"  ", None, Language::Chinese)
        .unwrap();
    assert_eq!(result.text, "[hə'ləʊ]\nint. 喂；你好");

    let no_phonetic = backend
        .translate("C++", Some(Language::English), Language::Chinese)
        .unwrap();
    assert_eq!(no_phonetic.text, "C++ 语言");

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn missing_entry_returns_runtime_error() {
    let dir = temp_dir("not-found");
    let db_path = create_fixture_db(&dir);
    let backend = EcdictBackend::new(db_path);
    let err = backend
        .translate(
            "nonexistentword",
            Some(Language::English),
            Language::Chinese,
        )
        .err()
        .unwrap();
    assert!(!err.is_configuration());
    let _ = fs::remove_dir_all(dir);
}

fn write_test_zip(zip_path: &std::path::Path, entry_name: &str, bytes: &[u8]) {
    use std::io::Write as _;
    let file = fs::File::create(zip_path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file(entry_name, options).unwrap();
    writer.write_all(bytes).unwrap();
    writer.finish().unwrap();
}

#[test]
fn extracts_stardict_db_atomically_and_deletes_it() {
    let dir = temp_dir("extract");
    let zip_path = dir.join("ecdict.zip");
    let target_db = dir.join("nested").join("stardict.db");
    write_test_zip(&zip_path, "stardict.db", b"sqlite-fixture-bytes");

    extract_stardict_db(&zip_path, &target_db).unwrap();
    assert_eq!(fs::read(&target_db).unwrap(), b"sqlite-fixture-bytes");

    delete_database(&target_db).unwrap();
    assert!(!target_db.exists());
    // Deleting a non-existent file succeeds idempotently.
    delete_database(&target_db).unwrap();

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn extraction_fails_cleanly_when_stardict_db_is_missing() {
    let dir = temp_dir("missing-entry");
    let zip_path = dir.join("ecdict.zip");
    let target_db = dir.join("stardict.db");
    write_test_zip(&zip_path, "other.txt", b"hello");

    assert!(extract_stardict_db(&zip_path, &target_db).is_err());
    assert!(!target_db.exists());
    let entries: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec!["ecdict.zip"]);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn ecdict_provider_has_no_icon() {
    assert!(ECDICT_PROVIDER.icon().is_none());
    assert_eq!(ECDICT_PROVIDER.id(), ProviderId("ecdict"));
    assert!(!ECDICT_PROVIDER.default_enabled());
}
