"""Check the 3-second stereo PCM render of verify.rpp."""
import sys
import wave

with wave.open(sys.argv[1], "rb") as wav:
    if (wav.getnchannels(), wav.getsampwidth(), wav.getframerate(), wav.getnframes()) != (
        2, 3, 48000, 144000
    ):
        sys.exit("Expected 3 seconds of stereo 24-bit PCM at 48 kHz")
    data = wav.readframes(wav.getnframes())

if "--bend" in sys.argv:
    traces = [[], [], []]
    for i in range(0, len(data), 6):
        tag = round(int.from_bytes(data[i:i+3], "little", signed=True) / 256)
        if not tag:
            continue
        tick = i // 6 - (tag >> 8)
        msg = tag & 255
        value = round(int.from_bytes(data[i+3:i+6], "little", signed=True) / 512)
        if msg not in (128, 144, 224) or tick < 0:
            sys.exit(f"Unexpected MIDI channel, message or trace overflow at {tick}")
        traces[tick // 48000].append((tick, msg, value))
        print(tick, msg, value)
    for sec, trace in enumerate(traces):
        notes = [(m == 144 and v >= 128, v & 127) for _, m, v in trace if m != 224]
        bends = [v for _, m, v in trace if m == 224]
        if (notes != [(True, 69), (False, 69)] or not bends
                or trace[-1][1:] != (224, 8192)
                or (max(bends) < 16200 if sec == 0 else min(bends) > 184)):
            sys.exit(f"Unexpected bend or note sequence at second {sec}")
    sys.exit(0)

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
