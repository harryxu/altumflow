use std::{
    collections::{HashMap, HashSet},
    env,
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use rusqlite::{Connection, OpenFlags, params};
use serde_json::Value;

use super::{
    Language, ProviderId, Translation, TranslationBackend, TranslationError, TranslationProvider,
};

pub(crate) const FREEDICT_PROVIDER: FreeDictProvider = FreeDictProvider;
pub(crate) const CATALOG_URL: &str = "https://freedict.org/freedict-database.json";
pub(crate) const MISSING_DATABASE_ERROR: &str =
    "Download the required FreeDict dictionary in Settings.";
pub(crate) const NO_DATABASES_ERROR: &str = "Download a FreeDict dictionary in Settings.";

const TRIM_CHARS: &[char] = &[
    ' ', '\t', '\n', '\r', '.', ',', '!', '?', ';', ':', '\'', '"', '(', ')', '[', ']', '{', '}',
    '“', '”', '‘', '’', '。', '，', '！', '？', '；', '：', '（', '）', '「', '」', '『', '』',
];

pub(crate) struct FreeDictProvider;

impl TranslationProvider for FreeDictProvider {
    fn id(&self) -> ProviderId {
        ProviderId("freedict")
    }

    fn name(&self) -> &'static str {
        "FreeDict"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LanguagePair {
    pub(crate) source: Language,
    pub(crate) target: Language,
}

impl LanguagePair {
    pub(crate) fn new(source: Language, target: Language) -> Self {
        Self { source, target }
    }

    pub(crate) fn file_stem(self) -> String {
        format!(
            "{}-{}",
            language_code(self.source),
            language_code(self.target)
        )
    }

    pub(crate) fn db_path(self, data_dir: &Path) -> PathBuf {
        data_dir.join(format!("{}.db", self.file_stem()))
    }

    pub(crate) fn display_name(self) -> String {
        format!("{} → {}", self.source.name(), self.target.name())
    }
}

pub(crate) fn language_code(language: Language) -> &'static str {
    match language {
        Language::English => "eng",
        Language::Chinese => "zho",
        Language::Japanese => "jpn",
        Language::Korean => "kor",
        Language::French => "fra",
        Language::German => "deu",
    }
}

fn language_from_code(code: &str) -> Option<Language> {
    match code {
        "eng" => Some(Language::English),
        "zho" | "cmn" | "chi" => Some(Language::Chinese),
        "jpn" => Some(Language::Japanese),
        "kor" => Some(Language::Korean),
        "fra" | "fre" => Some(Language::French),
        "deu" | "ger" => Some(Language::German),
        _ => None,
    }
}

pub(crate) fn default_data_dir() -> Option<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .map(|path| path.join("altumflow/freedict"))
}

pub(crate) fn catalog_cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join("catalog.json")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CatalogEntry {
    pub(crate) pair: LanguagePair,
    pub(crate) freedict_name: String,
    pub(crate) version: String,
    pub(crate) download_url: String,
    pub(crate) size_bytes: Option<u64>,
    pub(crate) headwords: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Catalog {
    entries: HashMap<LanguagePair, CatalogEntry>,
}

impl Catalog {
    pub(crate) fn get(&self, pair: LanguagePair) -> Option<&CatalogEntry> {
        self.entries.get(&pair)
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn has_target(&self, target: Language) -> bool {
        self.entries.keys().any(|pair| pair.target == target)
    }
}

pub(crate) fn parse_catalog_json(bytes: &[u8]) -> Result<Catalog, String> {
    let root: Value = serde_json::from_slice(bytes)
        .map_err(|error| format!("Could not parse FreeDict catalog JSON: {error}"))?;
    let items = root
        .as_array()
        .ok_or_else(|| "Unexpected FreeDict catalog format.".to_owned())?;

    let mut entries: HashMap<LanguagePair, CatalogEntry> = HashMap::new();
    for item in items {
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        let mut parts = name.split('-');
        let (Some(src_code), Some(dst_code), None) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (Some(source), Some(target)) =
            (language_from_code(src_code), language_from_code(dst_code))
        else {
            continue;
        };
        if source == target {
            continue;
        }
        let Some(releases) = item.get("releases").and_then(Value::as_array) else {
            continue;
        };
        let Some(dictd_release) = releases.iter().find(|release| {
            release
                .get("platform")
                .and_then(Value::as_str)
                .is_some_and(|platform| platform.eq_ignore_ascii_case("dictd"))
                && release
                    .get("URL")
                    .and_then(Value::as_str)
                    .is_some_and(|url| !url.trim().is_empty())
        }) else {
            continue;
        };

        let download_url = dictd_release["URL"].as_str().unwrap().trim().to_owned();
        let version = dictd_release
            .get("version")
            .and_then(Value::as_str)
            .or_else(|| item.get("edition").and_then(Value::as_str))
            .or_else(|| item.get("version").and_then(Value::as_str))
            .unwrap_or("")
            .trim()
            .to_owned();
        let size_bytes = dictd_release.get("size").and_then(parse_u64_value);
        let headwords = item
            .get("headwords")
            .or_else(|| item.get("headcount"))
            .and_then(parse_u64_value);

        let pair = LanguagePair::new(source, target);
        let candidate = CatalogEntry {
            pair,
            freedict_name: name.to_owned(),
            version,
            download_url,
            size_bytes,
            headwords,
        };

        let replace = match entries.get(&pair) {
            None => true,
            Some(existing) => candidate.headwords.unwrap_or(0) > existing.headwords.unwrap_or(0),
        };
        if replace {
            entries.insert(pair, candidate);
        }
    }

    Ok(Catalog { entries })
}

fn parse_u64_value(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

pub(crate) fn load_cached_catalog(data_dir: &Path) -> Option<Catalog> {
    let bytes = fs::read(catalog_cache_path(data_dir)).ok()?;
    parse_catalog_json(&bytes).ok()
}

pub(crate) fn fetch_catalog(data_dir: &Path) -> Result<Catalog, String> {
    let output = Command::new("curl")
        .args([
            "-L",
            "--compressed",
            "--fail",
            "--silent",
            "--show-error",
            "--connect-timeout",
            "20",
            "--speed-limit",
            "1024",
            "--speed-time",
            "30",
            CATALOG_URL,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("Could not start curl to fetch FreeDict catalog: {error}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let detail = if stderr.is_empty() {
            format!("curl exited with status {}", output.status)
        } else {
            stderr
        };
        return Err(format!("Could not fetch FreeDict catalog: {detail}"));
    }

    let catalog = parse_catalog_json(&output.stdout)?;
    if fs::create_dir_all(data_dir).is_ok() {
        let cache_path = catalog_cache_path(data_dir);
        let temp_path = data_dir.join(format!(".catalog-{}.json.tmp", std::process::id()));
        if fs::write(&temp_path, &output.stdout).is_ok() {
            let _ = fs::rename(&temp_path, &cache_path);
        }
    }
    Ok(catalog)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InstalledDictionary {
    pub(crate) pair: LanguagePair,
    pub(crate) db_path: PathBuf,
    pub(crate) size_bytes: u64,
    pub(crate) version: Option<String>,
    pub(crate) headwords: Option<u64>,
}

pub(crate) fn installed_dictionary(
    data_dir: &Path,
    pair: LanguagePair,
) -> Option<InstalledDictionary> {
    let db_path = pair.db_path(data_dir);
    let meta = fs::metadata(&db_path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let (version, headwords) = read_db_metadata(&db_path);
    Some(InstalledDictionary {
        pair,
        db_path,
        size_bytes: meta.len(),
        version,
        headwords,
    })
}

pub(crate) fn list_installed_dictionaries(data_dir: &Path) -> Vec<InstalledDictionary> {
    let mut installed = Vec::new();
    for source in Language::ALL {
        for target in Language::ALL {
            if source == target {
                continue;
            }
            if let Some(dict) = installed_dictionary(data_dir, LanguagePair::new(source, target)) {
                installed.push(dict);
            }
        }
    }
    installed
}

pub(crate) fn delete_dictionary(data_dir: &Path, pair: LanguagePair) -> io::Result<()> {
    match fs::remove_file(pair.db_path(data_dir)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn read_db_metadata(db_path: &Path) -> (Option<String>, Option<u64>) {
    let Ok(conn) = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return (None, None);
    };
    let version = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'version'",
            [],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .filter(|value| !value.trim().is_empty());
    let headwords = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'headwords'",
            [],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .and_then(|value| value.parse::<u64>().ok());
    (version, headwords)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DownloadStage {
    Downloading {
        bytes: u64,
        total_bytes: Option<u64>,
    },
    Extracting,
    Importing,
}

pub(crate) fn download_dictionary(
    data_dir: &Path,
    entry: &CatalogEntry,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(DownloadStage),
) -> Result<(), String> {
    fs::create_dir_all(data_dir)
        .map_err(|error| format!("Could not create FreeDict data directory: {error}"))?;

    let archive_path = data_dir.join(format!(
        ".freedict-{}-{}.tar.xz.tmp",
        entry.pair.file_stem(),
        std::process::id()
    ));
    let _ = fs::remove_file(&archive_path);

    let mut child = Command::new("curl")
        .args(["-L", "--fail", "--silent", "--show-error", "--output"])
        .arg(&archive_path)
        .arg(&entry.download_url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start curl to download FreeDict: {error}"))?;

    let download_result = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            break Err("Download cancelled.".to_owned());
        }
        let bytes = fs::metadata(&archive_path).map(|m| m.len()).unwrap_or(0);
        on_progress(DownloadStage::Downloading {
            bytes,
            total_bytes: entry.size_bytes,
        });
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    break Ok(());
                }
                let output = child.wait_with_output().ok();
                let stderr = output
                    .as_ref()
                    .map(|out| String::from_utf8_lossy(&out.stderr).trim().to_owned())
                    .unwrap_or_default();
                let detail = if stderr.is_empty() {
                    format!("curl exited with status {status}")
                } else {
                    stderr
                };
                break Err(format!("Could not download FreeDict dictionary: {detail}"));
            }
            Ok(None) => thread::sleep(Duration::from_millis(150)),
            Err(error) => {
                let _ = child.kill();
                break Err(format!("Failed while waiting for curl: {error}"));
            }
        }
    };

    if let Err(error) = download_result {
        let _ = fs::remove_file(&archive_path);
        return Err(error);
    }

    if cancel.load(Ordering::Relaxed) {
        let _ = fs::remove_file(&archive_path);
        return Err("Download cancelled.".to_owned());
    }

    on_progress(DownloadStage::Extracting);
    let target_db = entry.pair.db_path(data_dir);
    let import_result = import_dictd_archive(&archive_path, &target_db, entry, cancel, &mut on_progress);
    let _ = fs::remove_file(&archive_path);
    import_result
}

pub(crate) fn import_dictd_archive(
    archive_path: &Path,
    target_db_path: &Path,
    entry: &CatalogEntry,
    cancel: &AtomicBool,
    on_progress: &mut impl FnMut(DownloadStage),
) -> Result<(), String> {
    let parent = target_db_path
        .parent()
        .ok_or_else(|| "Invalid FreeDict database path.".to_owned())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("Could not create FreeDict data directory: {error}"))?;

    let extract_dir = parent.join(format!(
        ".freedict-extract-{}-{}",
        entry.pair.file_stem(),
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&extract_dir);
    fs::create_dir_all(&extract_dir)
        .map_err(|error| format!("Could not create temporary extraction directory: {error}"))?;

    let result = (|| -> Result<(), String> {
        let tar_output = Command::new("tar")
            .arg("-xf")
            .arg(archive_path)
            .arg("-C")
            .arg(&extract_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|error| format!("Could not start tar to extract FreeDict archive: {error}"))?;
        if !tar_output.status.success() {
            let stderr = String::from_utf8_lossy(&tar_output.stderr)
                .trim()
                .to_owned();
            let detail = if stderr.is_empty() {
                format!("tar exited with status {}", tar_output.status)
            } else {
                stderr
            };
            return Err(format!("Could not extract FreeDict archive: {detail}"));
        }

        if cancel.load(Ordering::Relaxed) {
            return Err("Download cancelled.".to_owned());
        }

        let (index_path, dict_path) = find_dictd_files(&extract_dir)?;
        let index_text = fs::read_to_string(&index_path)
            .map_err(|error| format!("Could not read FreeDict index file: {error}"))?;
        let dict_bytes = read_dict_bytes(&dict_path)?;

        if cancel.load(Ordering::Relaxed) {
            return Err("Download cancelled.".to_owned());
        }

        on_progress(DownloadStage::Importing);
        import_dictd_data(&index_text, &dict_bytes, target_db_path, entry, cancel)
    })();

    let _ = fs::remove_dir_all(&extract_dir);
    result
}

fn find_dictd_files(dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    let mut stack = vec![dir.to_path_buf()];
    let mut index_file = None;
    let mut dict_dz_file = None;
    let mut dict_plain_file = None;

    while let Some(current) = stack.pop() {
        let entries = fs::read_dir(&current)
            .map_err(|error| format!("Could not inspect extracted archive: {error}"))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.ends_with(".index") && index_file.is_none() {
                index_file = Some(path);
            } else if name.ends_with(".dict.dz") && dict_dz_file.is_none() {
                dict_dz_file = Some(path);
            } else if name.ends_with(".dict") && dict_plain_file.is_none() {
                dict_plain_file = Some(path);
            }
        }
    }

    let index_path = index_file
        .ok_or_else(|| "The downloaded FreeDict archive does not contain a .index file.".to_owned())?;
    let dict_path = dict_dz_file
        .or(dict_plain_file)
        .ok_or_else(|| "The downloaded FreeDict archive does not contain a .dict file.".to_owned())?;
    Ok((index_path, dict_path))
}

fn read_dict_bytes(dict_path: &Path) -> Result<Vec<u8>, String> {
    let is_dz = dict_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".dz"));
    if !is_dz {
        return fs::read(dict_path)
            .map_err(|error| format!("Could not read FreeDict dictionary file: {error}"));
    }

    let output = Command::new("gzip")
        .args(["-dc"])
        .arg(dict_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("Could not start gzip to decompress FreeDict data: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let detail = if stderr.is_empty() {
            format!("gzip exited with status {}", output.status)
        } else {
            stderr
        };
        return Err(format!("Could not decompress FreeDict data: {detail}"));
    }
    Ok(output.stdout)
}

pub(crate) fn import_dictd_data(
    index_text: &str,
    dict_bytes: &[u8],
    target_db_path: &Path,
    entry: &CatalogEntry,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let parent = target_db_path
        .parent()
        .ok_or_else(|| "Invalid FreeDict database path.".to_owned())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("Could not create FreeDict data directory: {error}"))?;

    let temp_db = parent.join(format!(
        ".{}.{}.db.tmp",
        entry.pair.file_stem(),
        std::process::id()
    ));
    let _ = fs::remove_file(&temp_db);

    let result = (|| -> Result<(), String> {
        let mut conn = Connection::open(&temp_db)
            .map_err(|error| format!("Could not create FreeDict SQLite database: {error}"))?;
        conn.execute_batch(
            "PRAGMA synchronous = OFF;
             PRAGMA journal_mode = OFF;
             CREATE TABLE meta (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL
             );
             CREATE TABLE entries (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 word TEXT NOT NULL,
                 word_lower TEXT NOT NULL,
                 definition TEXT NOT NULL
             );",
        )
        .map_err(|error| format!("Could not initialize FreeDict database schema: {error}"))?;

        let tx = conn
            .transaction()
            .map_err(|error| format!("Could not begin FreeDict import transaction: {error}"))?;

        let mut imported_count: u64 = 0;
        {
            let mut stmt = tx
                .prepare("INSERT INTO entries (word, word_lower, definition) VALUES (?1, ?2, ?3)")
                .map_err(|error| format!("Could not prepare FreeDict insert statement: {error}"))?;

            for (row_idx, line) in index_text.lines().enumerate() {
                if row_idx % 1024 == 0 && cancel.load(Ordering::Relaxed) {
                    return Err("Download cancelled.".to_owned());
                }
                let mut columns = line.split('\t');
                let (Some(headword), Some(offset_b64), Some(length_b64)) =
                    (columns.next(), columns.next(), columns.next())
                else {
                    continue;
                };
                let headword = headword.trim();
                if headword.is_empty() || headword.starts_with("00-database-") {
                    continue;
                }
                let (Some(offset), Some(length)) = (
                    decode_dictd_b64(offset_b64),
                    decode_dictd_b64(length_b64),
                ) else {
                    continue;
                };
                let Some(end) = offset.checked_add(length) else {
                    continue;
                };
                if end > dict_bytes.len() {
                    continue;
                }
                let raw = String::from_utf8_lossy(&dict_bytes[offset..end]);
                let definition = raw.trim();
                if definition.is_empty() {
                    continue;
                }
                let word_lower = headword.to_lowercase();
                stmt.execute(params![headword, word_lower, definition])
                    .map_err(|error| format!("Could not insert FreeDict entry: {error}"))?;
                imported_count += 1;
            }
        }

        if imported_count == 0 {
            return Err("No dictionary entries found in FreeDict archive.".to_owned());
        }

        tx.execute(
            "CREATE INDEX idx_entries_word_lower ON entries(word_lower)",
            [],
        )
        .map_err(|error| format!("Could not index FreeDict database: {error}"))?;

        let meta_rows = [
            ("source", language_code(entry.pair.source).to_owned()),
            ("target", language_code(entry.pair.target).to_owned()),
            ("version", entry.version.clone()),
            ("freedict_name", entry.freedict_name.clone()),
            ("headwords", imported_count.to_string()),
        ];
        for (key, value) in meta_rows {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)",
                params![key, value],
            )
            .map_err(|error| format!("Could not write FreeDict metadata: {error}"))?;
        }

        tx.commit()
            .map_err(|error| format!("Could not commit FreeDict database: {error}"))?;
        drop(conn);

        if let Ok(file) = File::open(&temp_db) {
            let _ = file.sync_all();
        }
        fs::rename(&temp_db, target_db_path)
            .map_err(|error| format!("Could not save FreeDict database: {error}"))?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp_db);
    }
    result
}

pub(crate) fn decode_dictd_b64(input: &str) -> Option<usize> {
    if input.is_empty() {
        return None;
    }
    let mut value: usize = 0;
    for byte in input.bytes() {
        let digit = match byte {
            b'A'..=b'Z' => (byte - b'A') as usize,
            b'a'..=b'z' => (byte - b'a' + 26) as usize,
            b'0'..=b'9' => (byte - b'0' + 52) as usize,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        value = value.checked_mul(64)?.checked_add(digit)?;
    }
    Some(value)
}

pub(crate) struct FreeDictBackend {
    data_dir: PathBuf,
}

impl FreeDictBackend {
    pub(crate) fn new(data_dir: PathBuf) -> Self {
        Self { data_dir }
    }
}

impl TranslationBackend for FreeDictBackend {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, TranslationError> {
        let cleaned = source.trim_matches(TRIM_CHARS);

        match source_language {
            Some(src) => {
                if src == target {
                    return Err(TranslationError::Runtime(
                        "Source and target languages must be different.",
                    ));
                }
                let pair = LanguagePair::new(src, target);
                let db_path = pair.db_path(&self.data_dir);
                if !db_path.is_file() {
                    if let Some(catalog) = load_cached_catalog(&self.data_dir)
                        && catalog.get(pair).is_none()
                    {
                        return Err(TranslationError::Runtime(
                            "FreeDict does not support this language pair.",
                        ));
                    }
                    return Err(TranslationError::Configuration(MISSING_DATABASE_ERROR));
                }
                if cleaned.is_empty() {
                    return Err(TranslationError::Runtime("No entry found in FreeDict."));
                }
                match query_database(&db_path, cleaned)? {
                    Some(text) => Ok(Translation { text }),
                    None => Err(TranslationError::Runtime("No entry found in FreeDict.")),
                }
            }
            None => {
                let candidates: Vec<Language> = candidate_source_languages(cleaned)
                    .into_iter()
                    .filter(|&src| {
                        src != target
                            && LanguagePair::new(src, target)
                                .db_path(&self.data_dir)
                                .is_file()
                    })
                    .collect();

                if candidates.is_empty() {
                    if let Some(catalog) = load_cached_catalog(&self.data_dir)
                        && !catalog.has_target(target)
                    {
                        return Err(TranslationError::Runtime(
                            "FreeDict does not support this target language.",
                        ));
                    }
                    return Err(TranslationError::Configuration(NO_DATABASES_ERROR));
                }

                if cleaned.is_empty() {
                    return Err(TranslationError::Runtime("No entry found in FreeDict."));
                }

                for src in candidates {
                    let db_path = LanguagePair::new(src, target).db_path(&self.data_dir);
                    if let Some(text) = query_database(&db_path, cleaned)? {
                        return Ok(Translation { text });
                    }
                }
                Err(TranslationError::Runtime("No entry found in FreeDict."))
            }
        }
    }
}

fn candidate_source_languages(text: &str) -> [Language; 6] {
    let has_kana = text
        .chars()
        .any(|ch| matches!(ch, '\u{3040}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}'));
    if has_kana {
        return [
            Language::Japanese,
            Language::Chinese,
            Language::English,
            Language::German,
            Language::French,
            Language::Korean,
        ];
    }

    let has_hangul = text
        .chars()
        .any(|ch| matches!(ch, '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}'));
    if has_hangul {
        return [
            Language::Korean,
            Language::English,
            Language::Japanese,
            Language::Chinese,
            Language::German,
            Language::French,
        ];
    }

    let has_han = text
        .chars()
        .any(|ch| matches!(ch, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}'));
    if has_han {
        return [
            Language::Chinese,
            Language::Japanese,
            Language::English,
            Language::Korean,
            Language::German,
            Language::French,
        ];
    }

    let has_german = text.chars().any(|ch| matches!(ch, 'ä' | 'ö' | 'ü' | 'ß' | 'Ä' | 'Ö' | 'Ü'));
    if has_german {
        return [
            Language::German,
            Language::English,
            Language::French,
            Language::Japanese,
            Language::Chinese,
            Language::Korean,
        ];
    }

    let has_french = text.chars().any(|ch| {
        matches!(
            ch,
            'é' | 'è' | 'ê' | 'ë' | 'à' | 'â' | 'ç' | 'î' | 'ï' | 'ô' | 'ù' | 'û' | 'ÿ' | 'œ' | 'æ'
                | 'É' | 'È' | 'Ê' | 'Ë' | 'À' | 'Â' | 'Ç' | 'Î' | 'Ï' | 'Ô' | 'Ù' | 'Û' | 'Ÿ' | 'Œ' | 'Æ'
        )
    });
    if has_french {
        return [
            Language::French,
            Language::English,
            Language::German,
            Language::Japanese,
            Language::Chinese,
            Language::Korean,
        ];
    }

    [
        Language::English,
        Language::German,
        Language::French,
        Language::Japanese,
        Language::Chinese,
        Language::Korean,
    ]
}

fn query_database(db_path: &Path, word: &str) -> Result<Option<String>, TranslationError> {
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| TranslationError::Runtime("Could not open the local FreeDict database."))?;
    let word_lower = word.to_lowercase();
    let mut stmt = conn
        .prepare(
            "SELECT definition FROM entries
             WHERE word_lower = ?1
             ORDER BY CASE WHEN word = ?2 THEN 0 ELSE 1 END, id ASC
             LIMIT 10",
        )
        .map_err(|_| TranslationError::Runtime("Could not query the local FreeDict database."))?;
    let rows = stmt
        .query_map(params![word_lower, word], |row| row.get::<_, String>(0))
        .map_err(|_| TranslationError::Runtime("Could not query the local FreeDict database."))?;

    let mut seen = HashSet::new();
    let mut definitions = Vec::new();
    for row in rows {
        let def = row
            .map_err(|_| TranslationError::Runtime("Could not query the local FreeDict database."))?;
        let trimmed = def.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            definitions.push(trimmed.to_owned());
        }
    }

    if definitions.is_empty() {
        Ok(None)
    } else {
        Ok(Some(definitions.join("\n\n")))
    }
}

#[cfg(test)]
mod tests;
