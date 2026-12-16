mod piper;

use std::{
    env,
    io::{self, BufRead, Write},
    path::PathBuf,
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use rodio::{OutputStreamBuilder, Sink, buffer::SamplesBuffer};

fn progress(reply: &mut dyn Write) -> Result<(), u8> {
    reply
        .write_all(b".")
        .and_then(|_| reply.flush())
        .map_err(|_| b'E')
}

fn play(voice: &mut piper::Voice, line: &str, reply: &mut impl Write) -> Result<(), u8> {
    let request: serde_json::Value = serde_json::from_str(line).map_err(|_| b'E')?;
    let text = request["text"].as_str().ok_or(b'E')?;
    let rate = request["rate"].as_f64().ok_or(b'E')? as f32;
    if !rate.is_finite() || rate <= 0.0 {
        return Err(b'E');
    }
    let failed = Arc::new(AtomicBool::new(false));
    let error = failed.clone();
    let mut stream = OutputStreamBuilder::from_default_device()
        .map_err(|_| b'A')?
        .with_error_callback(move |_| error.store(true, Ordering::Release))
        .open_stream_or_fallback()
        .map_err(|_| b'A')?;
    stream.log_on_drop(false);
    let sink = Sink::connect_new(stream.mixer());
    // Bound lookahead and report actual playback progress during long sentences.
    let wait = |remaining, reply: &mut dyn Write| {
        let mut position = sink.get_pos();
        while sink.len() > remaining {
            if failed.load(Ordering::Acquire) {
                return Err(b'A');
            }
            thread::sleep(Duration::from_millis(20));
            if sink.get_pos().saturating_sub(position) >= Duration::from_secs(10) {
                progress(reply)?;
                position = sink.get_pos();
            }
        }
        Ok(())
    };
    voice.synthesize(text, rate, |sample_rate, samples| {
        sink.append(SamplesBuffer::new(1, sample_rate, samples));
        progress(reply)?;
        wait(1, reply)
    })?;
    wait(0, reply)
}

fn main() -> io::Result<ExitCode> {
    let data = env::current_exe()?.parent().unwrap().join("espeak-ng-data");
    let model = env::args_os().nth(1).expect("model path or --check");
    let mut reply = io::stdout().lock();
    if !piper::compatible() || !data.join("phondata").is_file() {
        reply.write_all(b"I")?;
        return Ok(ExitCode::FAILURE);
    }
    if model == "--version" {
        writeln!(reply, "{}", env!("CARGO_PKG_VERSION"))?;
        return Ok(ExitCode::SUCCESS);
    }
    if model == "--protocol-version" {
        writeln!(reply, "{}", include_str!("../../protocol-version").trim())?;
        return Ok(ExitCode::SUCCESS);
    }
    if model == "--check" {
        return Ok(ExitCode::SUCCESS);
    }
    let Some(mut voice) = piper::Voice::load(&PathBuf::from(model), &data) else {
        reply.write_all(b"M")?;
        return Ok(ExitCode::FAILURE);
    };
    for line in io::stdin().lock().lines() {
        let status = play(&mut voice, &line?, &mut reply).err().unwrap_or(b'D');
        reply.write_all(&[status])?;
        reply.flush()?;
    }
    Ok(ExitCode::SUCCESS)
}
