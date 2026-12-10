use std::{
    env,
    ffi::OsStr,
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use zip::ZipArchive;

use super::{
    Language, ProviderId, Translation, TranslationBackend, TranslationError, TranslationProvider,
};

pub(crate) const ECDICT_PROVIDER: EcdictProvider = EcdictProvider;
pub(crate) const MISSING_DATABASE_ERROR: &str = "Download the ECDICT database in Settings.";

pub(crate) struct EcdictProvider;

impl TranslationProvider for EcdictProvider {
    fn id(&self) -> ProviderId {
        ProviderId("ecdict")
    }

    fn name(&self) -> &'static str {
        "ECDICT"
    }
}

pub(crate) const ECDICT_ARCHIVE_URL: &str =
    "https://github.com/skywind3000/ECDICT/releases/download/1.0.28/ecdict-sqlite-28.zip";

const TRIM_CHARS: &[char] = &[
    ' ', '\t', '\n', '\r', '.', ',', '!', '?', ';', ':', '\'', '"', '(', ')', '[', ']', '{', '}',
    '“', '”', '‘', '’',
];

pub(crate) struct EcdictBackend {
    db_path: PathBuf,
}

impl EcdictBackend {
    pub(crate) fn new(db_path: PathBuf) -> Self {
        Self { db_path }
    }
}

impl TranslationBackend for EcdictBackend {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, TranslationError> {
        if !self.db_path.is_file() {
            return Err(TranslationError::Configuration(MISSING_DATABASE_ERROR));
        }
        if target != Language::Chinese
            || matches!(source_language, Some(language) if language != Language::English)
        {
            return Err(TranslationError::Runtime(
                "ECDICT only supports translating English to Chinese.",
            ));
        }

        let cleaned = source.trim_matches(TRIM_CHARS);
        if cleaned.is_empty() {
            return Err(TranslationError::Runtime("No entry found in ECDICT."));
        }

        let conn = Connection::open_with_flags(&self.db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| TranslationError::Runtime("Could not open the local ECDICT database."))?;

        let entry = query_word(&conn, cleaned)?.or_else(|| {
            let sw = strip_word(cleaned);
            if sw.is_empty() {
                None
            } else {
                query_sw(&conn, &sw).ok().flatten()
            }
        });

        let Some((phonetic, translation)) = entry else {
            return Err(TranslationError::Runtime("No entry found in ECDICT."));
        };

        let translation = translation.trim();
        if translation.is_empty() {
            return Err(TranslationError::Runtime("No entry found in ECDICT."));
        }
        let phonetic = phonetic.as_deref().map(str::trim).unwrap_or("");
        let text = if phonetic.is_empty() {
            translation.to_owned()
        } else {
            format!("[{phonetic}]\n{translation}")
        };
        Ok(Translation { text })
    }
}

fn query_word(
    conn: &Connection,
    word: &str,
) -> Result<Option<(Option<String>, String)>, TranslationError> {
    conn.query_row(
        "SELECT phonetic, COALESCE(translation, '') FROM stardict WHERE lower(word) = lower(?1) LIMIT 1",
        [word],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map_err(|_| TranslationError::Runtime("Could not query the local ECDICT database."))
}

fn query_sw(
    conn: &Connection,
    sw: &str,
) -> Result<Option<(Option<String>, String)>, TranslationError> {
    conn.query_row(
        "SELECT phonetic, COALESCE(translation, '') FROM stardict WHERE sw = ?1 LIMIT 1",
        [sw],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map_err(|_| TranslationError::Runtime("Could not query the local ECDICT database."))
}

fn strip_word(word: &str) -> String {
    word.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

pub(crate) fn default_database_path() -> Option<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .map(|path| path.join("altumflow/ecdict/stardict.db"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DownloadStage {
    Downloading { bytes: u64 },
    Extracting,
}

pub(crate) fn download_database(
    target_db_path: &Path,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(DownloadStage),
) -> Result<(), String> {
    let parent = target_db_path
        .parent()
        .ok_or_else(|| "Invalid ECDICT database path.".to_owned())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("Could not create ECDICT data directory: {error}"))?;

    let archive_path = parent.join(format!(".ecdict-download-{}.zip.tmp", std::process::id()));
    let _ = fs::remove_file(&archive_path);

    let mut child = Command::new("curl")
        .args(["-L", "--fail", "--silent", "--show-error", "--output"])
        .arg(&archive_path)
        .arg(ECDICT_ARCHIVE_URL)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start curl to download ECDICT: {error}"))?;

    let download_result = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            break Err("Download cancelled.".to_owned());
        }
        let bytes = fs::metadata(&archive_path).map(|m| m.len()).unwrap_or(0);
        on_progress(DownloadStage::Downloading { bytes });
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
                break Err(format!("Could not download ECDICT database: {detail}"));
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
    let extract_result = extract_stardict_db(&archive_path, target_db_path);
    let _ = fs::remove_file(&archive_path);
    extract_result
}

pub(crate) fn extract_stardict_db(
    archive_path: &Path,
    target_db_path: &Path,
) -> Result<(), String> {
    let parent = target_db_path
        .parent()
        .ok_or_else(|| "Invalid ECDICT database path.".to_owned())?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("Could not create ECDICT data directory: {error}"))?;

    let file = File::open(archive_path)
        .map_err(|error| format!("Could not open downloaded ECDICT archive: {error}"))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|error| format!("Could not read downloaded ECDICT archive: {error}"))?;

    let entry_index = (0..archive.len())
        .find(|&index| {
            archive.by_index(index).ok().is_some_and(|entry| {
                !entry.is_dir()
                    && Path::new(entry.name()).file_name() == Some(OsStr::new("stardict.db"))
            })
        })
        .ok_or_else(|| "The downloaded archive does not contain stardict.db.".to_owned())?;

    let temp_db = parent.join(format!(".stardict.db.{}.tmp", std::process::id()));
    let result = (|| -> Result<(), String> {
        let mut entry = archive
            .by_index(entry_index)
            .map_err(|error| format!("Could not read stardict.db from archive: {error}"))?;
        let mut out = File::create(&temp_db)
            .map_err(|error| format!("Could not create temporary database file: {error}"))?;
        io::copy(&mut entry, &mut out)
            .map_err(|error| format!("Could not extract stardict.db: {error}"))?;
        out.sync_all()
            .map_err(|error| format!("Could not flush stardict.db to disk: {error}"))?;
        fs::rename(&temp_db, target_db_path)
            .map_err(|error| format!("Could not save stardict.db: {error}"))?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp_db);
    }
    result
}

pub(crate) fn delete_database(db_path: &Path) -> io::Result<()> {
    match fs::remove_file(db_path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests;
