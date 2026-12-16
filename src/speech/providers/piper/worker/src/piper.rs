//! libpiper C ABI. Only the worker links against the downloaded libraries.
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;

#[repr(C)]
struct Options {
    speaker_id: i32,
    length_scale: f32,
    noise_scale: f32,
    noise_w_scale: f32,
}

#[repr(C)]
struct Chunk {
    samples: *const f32,
    num_samples: usize,
    sample_rate: i32,
    is_last: bool,
    phonemes: *const u32,
    num_phonemes: usize,
    phoneme_ids: *const i32,
    num_phoneme_ids: usize,
    alignments: *const i32,
    num_alignments: usize,
}

#[link(name = "piper")]
unsafe extern "C" {
    fn piper_version() -> *const c_char;
    fn piper_create(
        model: *const c_char,
        config: *const c_char,
        data: *const c_char,
    ) -> *mut c_void;
    fn piper_free(synth: *mut c_void);
    fn piper_default_synthesize_options(synth: *mut c_void) -> Options;
    fn piper_synthesize_start(
        synth: *mut c_void,
        text: *const c_char,
        options: *const Options,
    ) -> i32;
    fn piper_synthesize_next(synth: *mut c_void, chunk: *mut Chunk) -> i32;
}

pub fn compatible() -> bool {
    // The library owns this static, terminated version string.
    let version = unsafe { CStr::from_ptr(piper_version()) };
    version.to_bytes() == env!("PIPER_VERSION").as_bytes()
}

pub struct Voice(*mut c_void);

impl Voice {
    pub fn load(model: &Path, data: &Path) -> Option<Self> {
        let model = CString::new(model.as_os_str().as_encoded_bytes()).ok()?;
        let data = CString::new(data.as_os_str().as_encoded_bytes()).ok()?;
        // A null config selects <model>.json. Piper copies paths during creation.
        let synth = unsafe { piper_create(model.as_ptr(), std::ptr::null(), data.as_ptr()) };
        if synth.is_null() {
            None
        } else {
            Some(Self(synth))
        }
    }

    pub fn synthesize(
        &mut self,
        text: &str,
        rate: f32,
        mut play: impl FnMut(u32, Vec<f32>) -> Result<(), u8>,
    ) -> Result<(), u8> {
        let text = CString::new(text).map_err(|_| b'E')?;
        // This worker exclusively owns a live synthesizer for the entire call.
        let mut options = unsafe { piper_default_synthesize_options(self.0) };
        options.length_scale = rate.recip();
        if unsafe { piper_synthesize_start(self.0, text.as_ptr(), &options) } != 0 {
            return Err(b'E');
        }
        let mut played = false;
        loop {
            // Null pointers and zero lengths represent an empty chunk.
            let mut chunk: Chunk = unsafe { std::mem::zeroed() };
            let status = unsafe { piper_synthesize_next(self.0, &mut chunk) };
            if status < 0 {
                return Err(b'E');
            }
            if chunk.num_samples > 0 {
                if chunk.samples.is_null() || chunk.sample_rate <= 0 {
                    return Err(b'E');
                }
                // The next call invalidates the buffer, while playback is asynchronous.
                let samples =
                    unsafe { std::slice::from_raw_parts(chunk.samples, chunk.num_samples) };
                play(chunk.sample_rate as u32, samples.to_vec())?;
                played = true;
            }
            // PIPER_DONE can carry the last (or only) audio chunk.
            if status == 1 {
                return if played { Ok(()) } else { Err(b'E') };
            }
        }
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        unsafe { piper_free(self.0) }
    }
}
