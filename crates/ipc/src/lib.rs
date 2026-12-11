use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const APP_ID: &str = "io.github.harryxu.Altumflow";
pub const MAX_SOURCE_BYTES: usize = 128 * 1024;
pub const DEFAULT_POPUP_WIDTH: f32 = 520.0;
pub const DEFAULT_POPUP_HEIGHT: f32 = 508.0;
pub const DEFAULT_TARGET_LANGUAGE: &str = "Chinese";
pub const DEFAULT_UI_IDLE_SECS: u64 = 30;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionState {
    pub width: f32,
    pub height: f32,
    pub source_language: Option<String>,
    pub target_language: String,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            width: DEFAULT_POPUP_WIDTH,
            height: DEFAULT_POPUP_HEIGHT,
            source_language: None,
            target_language: DEFAULT_TARGET_LANGUAGE.to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonToUi {
    Init {
        session_owner_pid: u32,
        auto_dismiss: bool,
        idle_timeout_secs: u64,
        session: SessionState,
    },
    Translate {
        seq: u64,
        source: Result<Option<String>, String>,
        elapsed_ms: u64,
    },
    OpenSettings {
        seq: u64,
    },
    Quit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiToDaemon {
    Ready,
    SessionUpdated(SessionState),
    IdleShutdownRequest { last_seq: u64 },
}

pub fn write_message<T: Serialize>(writer: &mut impl Write, message: &T) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()
}

pub fn read_message<T: DeserializeOwned>(reader: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = String::new();
    let bytes = reader.read_line(&mut line)?;
    if bytes == 0 {
        return Ok(None);
    }
    let message = serde_json::from_str(&line)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(Some(message))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn round_trips_daemon_to_ui_messages() {
        let messages = [
            DaemonToUi::Init {
                session_owner_pid: 1234,
                auto_dismiss: true,
                idle_timeout_secs: 30,
                session: SessionState {
                    width: 600.0,
                    height: 540.0,
                    source_language: Some("English".into()),
                    target_language: "Japanese".into(),
                },
            },
            DaemonToUi::Translate {
                seq: 1,
                source: Ok(Some("hello\nworld".into())),
                elapsed_ms: 12,
            },
            DaemonToUi::Translate {
                seq: 2,
                source: Ok(None),
                elapsed_ms: 0,
            },
            DaemonToUi::Translate {
                seq: 3,
                source: Err("selection failed".into()),
                elapsed_ms: 5,
            },
            DaemonToUi::OpenSettings { seq: 4 },
            DaemonToUi::Quit,
        ];

        let mut buffer = Vec::new();
        for message in &messages {
            write_message(&mut buffer, message).unwrap();
        }

        let mut cursor = Cursor::new(buffer);
        for expected in &messages {
            let actual: DaemonToUi = read_message(&mut cursor).unwrap().unwrap();
            assert_eq!(&actual, expected);
        }
        assert_eq!(read_message::<DaemonToUi>(&mut cursor).unwrap(), None);
    }

    #[test]
    fn round_trips_ui_to_daemon_messages() {
        let messages = [
            UiToDaemon::Ready,
            UiToDaemon::SessionUpdated(SessionState::default()),
            UiToDaemon::IdleShutdownRequest { last_seq: 7 },
        ];

        let mut buffer = Vec::new();
        for message in &messages {
            write_message(&mut buffer, message).unwrap();
        }

        let mut cursor = Cursor::new(buffer);
        for expected in &messages {
            let actual: UiToDaemon = read_message(&mut cursor).unwrap().unwrap();
            assert_eq!(&actual, expected);
        }
        assert_eq!(read_message::<UiToDaemon>(&mut cursor).unwrap(), None);
    }
}
