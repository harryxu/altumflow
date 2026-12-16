"""A session owns this process. One JSON line starts one local reading."""
import json
import os
import sys

# Keep library diagnostics separate from the reply channel.
reply = os.fdopen(os.dup(1), "wb", buffering=0)
os.dup2(2, 1)
try:
    import sounddevice as sd
    from piper_tts import PiperVoice, SynthesisConfig
except (ImportError, OSError):
    reply.write(b"I")
    sys.exit(1)


def play(voice, request):
    config = SynthesisConfig(length_scale=1.0 / request["rate"])
    played = False
    with sd.RawOutputStream(samplerate=voice.config.sample_rate, channels=1, dtype="int16") as stream:
        for chunk in voice.synthesize(request["text"], syn_config=config):
            stream.write(chunk.audio_int16_bytes)
            played = True
            reply.write(b".")
    # Closing the stream drains queued audio before the final reply.
    return b"D" if played else b"E"


try:
    voice = PiperVoice.load(sys.argv[1])
except Exception:
    reply.write(b"M")
    sys.exit(1)

for line in sys.stdin.buffer:
    try:
        reply.write(play(voice, json.loads(line)))
    except sd.PortAudioError:
        reply.write(b"A")
    except Exception:
        reply.write(b"E")
