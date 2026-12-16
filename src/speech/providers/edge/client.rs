//! The only module that knows about msedge-tts and its WebSocket protocol.
use std::time::Duration;

use msedge_tts::{
    tts::{
        SpeechConfig,
        stream::{
            SynthesizedResponse,
            smol_runtime::{ReceiverAsync, SenderAsync, msedge_tts_split_async},
        },
    },
    voice::smol_runtime::get_voices_list_async,
};
use smol::{
    Timer,
    future::or,
    io::{AsyncRead, AsyncWrite},
};

use super::SpeechError;

const NETWORK: SpeechError = SpeechError::Runtime(
    "Could not reach Microsoft Edge TTS. Check your connection and try again.",
);
const NO_AUDIO: SpeechError =
    SpeechError::Runtime("Microsoft Edge TTS returned no audio. Try another voice.");
const TIMEOUT: SpeechError = SpeechError::Runtime("Microsoft Edge TTS timed out.");

async fn timed<T>(work: impl Future<Output = Result<T, SpeechError>>) -> Result<T, SpeechError> {
    or(work, async {
        Timer::after(Duration::from_secs(20)).await;
        Err(TIMEOUT)
    })
    .await
}

pub async fn fetch_voices() -> Result<Vec<String>, SpeechError> {
    timed(async {
        let voices = get_voices_list_async().await.map_err(|_| NETWORK)?;
        Ok(voices
            .into_iter()
            .filter_map(|voice| voice.short_name)
            .collect())
    })
    .await
}

pub(super) trait Synthesis {
    async fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        rate: i32,
    ) -> Result<Vec<u8>, SpeechError>;
}

pub(super) async fn connect() -> Result<impl Synthesis, SpeechError> {
    timed(async { msedge_tts_split_async().await.map_err(|_| NETWORK) }).await
}

impl<T: AsyncRead + AsyncWrite + Unpin> Synthesis for (SenderAsync<T>, ReceiverAsync<T>) {
    async fn synthesize(
        &mut self,
        text: &str,
        voice: &str,
        rate: i32,
    ) -> Result<Vec<u8>, SpeechError> {
        let (locale, name) = voice.rsplit_once('-').ok_or(NO_AUDIO)?;
        let config = SpeechConfig {
            voice_name: format!("Microsoft Server Speech Text to Speech Voice ({locale}, {name})"),
            audio_format: "audio-24khz-48kbitrate-mono-mp3".into(),
            pitch: 0,
            rate,
            volume: 0,
        };
        timed(async {
            let (sender, reader) = self;
            sender.send(text, &config).await.map_err(|_| NETWORK)?;
            let mut audio = Vec::new();
            let mut empty = 0;
            // None also denotes a control frame. can_read becomes false at turn.end.
            while reader.can_read().await {
                match reader.read().await.map_err(|_| NETWORK)? {
                    Some(SynthesizedResponse::AudioBytes(bytes)) => {
                        if audio.len() + bytes.len() > 4 * 1024 * 1024 {
                            return Err(SpeechError::Runtime(
                                "Edge TTS audio exceeded the size limit.",
                            ));
                        }
                        audio.extend(bytes);
                        empty = 0;
                    }
                    Some(SynthesizedResponse::AudioMetadata(_)) => empty = 0,
                    None => {
                        // EOF before turn.end would otherwise loop without yielding.
                        empty += 1;
                        if empty > 8 {
                            return Err(NETWORK);
                        }
                    }
                }
            }
            if audio.is_empty() {
                Err(NO_AUDIO)
            } else {
                Ok(audio)
            }
        })
        .await
    }
}
