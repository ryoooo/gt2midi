"""Check the 3-second stereo PCM render of verify.rpp."""
import sys
import wave

with wave.open(sys.argv[1], "rb") as wav:
    if (wav.getnchannels(), wav.getsampwidth(), wav.getframerate(), wav.getnframes()) != (
        2, 3, 48000, 144000
    ):
        sys.exit("Expected 3 seconds of stereo 24-bit PCM at 48 kHz")
    data = wav.readframes(wav.getnframes())

for channel, event, reference in [(0, "On", 4800), (1, "Off", 28800)]:
    hits = []
    for i in range(3 * channel, len(data), 6):
        sample = int.from_bytes(data[i:i+3], "little", signed=True)
        if abs(sample) > 32768:
            hits.append((i // 6, round(sample / 65536)))
    print(event, hits[:10])
    if len(hits) != 3:
        sys.exit(f"Expected 3 {event} events, got {len(hits)}")
    for sec, (index, note) in enumerate(hits):
        delay = index - sec * 48000 - reference
        if note != 69 or not 0 <= delay <= (960 if channel == 0 else 1440):
            sys.exit(f"Unexpected {event} at sample {index}, note {note}")
