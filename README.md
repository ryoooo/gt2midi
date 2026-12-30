# gt2midi

Play a software instrument with a standard electric guitar. gt2midi is a CLAP effect that turns a clean mono guitar signal into MIDI notes and velocity in real time. It runs offline and needs no special pickup or virtual MIDI driver.

**Windows x64 · REAPER 7 · 48 kHz · Single notes only**

Play one note at a time. Version 0.1.0 does not track chords, pitch bends or MPE. Add a software instrument after gt2midi to hear the notes.

**macOS (untested).** A native macOS build may be possible. It would require a separate CLAP bundle. The Windows binary cannot run natively on macOS. No macOS build has been compiled or tested for this release.

## Install on Windows

1. Open [Releases](https://github.com/ryoooo/gt2midi/releases) and extract the Windows x64 ZIP.
2. Put `gt2midi.clap` in a folder you want to keep. In REAPER, add that folder under **Preferences → Plug-ins → CLAP** and rescan.
3. Set your audio device to **48 kHz**. Start with a 128-sample ASIO buffer. Try 64 if playback stays clean.

## Play your first note

1. Connect your guitar to your interface's instrument input. Create a track, select the corresponding **mono** input, arm the track and turn on input monitoring.
2. Add **CLAP: gt2midi** followed by a software instrument such as SampleTank 4 on the same track. Load a sound on MIDI channel 1.
3. Pick a single string, then mute it. If you hear nothing, turn on **Fixed A4 test**. Any pick above the gate should trigger MIDI note 69. Turn the test off to resume pitch tracking.

For troubleshooting, insert ReaControlMIDI between gt2midi and the instrument and open **Show Log**. In standard tuning, the open strings should produce notes 40, 45, 50, 55, 59 and 64 from low to high.

### Yamaha AG03MK2 example

Use the G input with **GUITAR** selected. Set **STREAMING OUT** to **DRY CH 1-2G** and choose **Yamaha Steinberg USB ASIO** in REAPER. Select **Mono → Input 2** on the track. A stereo 1/2 input sends the mic channel to the detector, which reads only the first channel.

To hear only the software instrument, turn on **MIX MINUS** and leave **Pass DI** off. See the [Yamaha front panel guide](https://manual.yamaha.com/pa/live_streaming/ag03_06/en-US/8410785419.html).

## Adjust tracking

| Control | Default | What to change |
| --- | --- | --- |
| Gate | −44 dBFS | Lower it for softer picking. Raise it if idle noise triggers notes. |
| Low MIDI / High MIDI | 40 / 88 | Set the lowest and highest notes to detect. For drop D, set Low MIDI to 38. |
| A4 | 440 Hz | Match your reference tuning. |
| Stable frames | 2 | Require more consecutive pitch estimates for stability. Each extra frame adds about 1 ms. |
| Pass DI | Off | Pass the original guitar audio to the next effect. |
| Fixed A4 test | Off | Test routing with a fixed pitch. |

## Adjust velocity

For a consistent attack, enable **Fixed Velocity** and set **Velocity Value** (1–127, default 100). This overrides the controls below. Actual loudness depends on the instrument and preset.

With **Fixed Velocity** off, the plugin applies the curve, gain and limits in that order.

| Control | Default | Range | Effect |
| --- | --- | --- | --- |
| Velocity Curve | 100% | 50–200% | Raise it to lift soft notes. |
| Velocity Gain | 100% | 50–300% | Scale the velocity of each note. |
| Min Velocity | 1 | 1–127 | Set the quietest attack. |
| Max Velocity | 127 | 1–127 | Cap the attack. If the limits cross, the maximum takes priority. |

## Build from source

Use stable Rust with the Windows x64 MSVC toolchain and Visual Studio C++ Build Tools. Run these commands in PowerShell from the repository root.

```powershell
cargo test --locked --release
cargo build --locked --release
New-Item -ItemType Directory -Force target/plugins
Copy-Item target/release/gt2midi.dll target/plugins/gt2midi.clap
```

Add `target/plugins` to REAPER's CLAP search path to test a local build. Close REAPER before replacing a loaded plugin.

Run `cargo run --locked --release --example bench` for synthetic tests. Append `-- take.wav` to inspect note events in a mono 48 kHz recording. These tests exclude driver and instrument latency.

For local secret scanning, install [prek](https://github.com/j178/prek) and [Gitleaks](https://github.com/gitleaks/gitleaks) on your PATH. Run `git config --local core.hooksPath .githooks` once after cloning. The hook runs `prek run gitleaks` on staged changes before each commit. To check the full history, run `gitleaks git --redact`.

## License

[MIT](LICENSE) © 2026 ryoooo. Third-party components retain their respective licenses.
