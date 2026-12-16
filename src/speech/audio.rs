//! Session-scoped MP3 playback. Drop the player to interrupt buffered audio.
use std::{
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink};
use smol::Timer;

use super::SpeechError;

const DEVICE: SpeechError =
    SpeechError::Runtime("Could not play speech on the audio output device.");

pub(super) struct AudioPlayer {
    sink: Sink,
    _stream: OutputStream,
    failed: Arc<AtomicBool>,
}

impl AudioPlayer {
    pub fn open() -> Result<Self, SpeechError> {
        let failed = Arc::new(AtomicBool::new(false));
        let error = failed.clone();
        let mut stream = OutputStreamBuilder::from_default_device()
            .map_err(|_| DEVICE)?
            .with_error_callback(move |_| error.store(true, Ordering::Release))
            .open_stream_or_fallback()
            .map_err(|_| DEVICE)?;
        stream.log_on_drop(false);
        Ok(Self {
            sink: Sink::connect_new(stream.mixer()),
            _stream: stream,
            failed,
        })
    }

    pub fn append(&self, bytes: Vec<u8>) -> Result<(), SpeechError> {
        let decoder = Decoder::try_from(Cursor::new(bytes))
            .map_err(|_| SpeechError::Runtime("Could not decode the speech audio."))?;
        self.sink.append(decoder);
        Ok(())
    }

    pub async fn wait_for_queue(&self, remaining: usize) -> Result<(), SpeechError> {
        while self.sink.len() > remaining {
            if self.failed.load(Ordering::Acquire) {
                return Err(DEVICE);
            }
            Timer::after(Duration::from_millis(20)).await;
        }
        Ok(())
    }
}
