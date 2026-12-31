# REAPER MIDI probes

Install ProbeSource and ProbeSink in REAPER's Effects folder and open verify.rpp with gt2midi.clap available. Render three seconds as stereo 24-bit PCM at 48 kHz with no normalization or dither. Run `python tests/reaper/check.py render.wav` for the default fixed-tone check.

For the bend check select Bend on ProbeSource and Bend trace on ProbeSink. Enable Pitch Bend in gt2midi with ±2 st and Articulation 40%, leaving Polyphonic and Fixed A4 test off. Render again and run `python tests/reaper/check.py render.wav --bend`. The first ramp rises two semitones, the next two descend. The checker prints sample index, MIDI status and 14-bit payload (LSB first). It expects one A4 per ramp on channel 1 followed by Note Off and a centered bend.

The trace serializes simultaneous messages into consecutive samples and encodes the delay in the left channel. A collision that would cross a block boundary fails the check. This is a MIDI diagnostic signal. Mute hardware monitoring.
