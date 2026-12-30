# gt2midi

**A real-time guitar-to-MIDI CLAP plugin written in Rust, designed for low-latency live performance.** Play software instruments with a standard electric guitar, without a special pickup or a virtual MIDI driver.

The plugin tracks single notes from a clean mono guitar signal and translates your picking dynamics into MIDI velocity. All processing runs locally.

**Windows x64 · CLAP · 48 kHz · Single notes only**

Tested in **REAPER 7**. Other DAWs may work if they can load CLAP audio effects and route MIDI from an effect to a software instrument. Other hosts have not been tested.

![gt2midi editor in REAPER showing an A4 note at MIDI velocity 101](assets/editor.png)

Play one note at a time. Version 0.1.0 does not track chords, pitch bends or MPE. Route your guitar input through gt2midi, then send its MIDI output to a software instrument.

**macOS (untested).** A native macOS build may be possible. It would require a separate CLAP bundle. The Windows binary cannot run natively on macOS. No macOS build has been compiled or tested for this release.

## Install on Windows

1. Open [Releases](https://github.com/ryoooo/gt2midi/releases) and extract the Windows x64 ZIP.
2. Copy `gt2midi.clap` to a folder your DAW scans for CLAP plugins and rescan.
3. Set your audio device to **48 kHz**. Start with a 128-sample ASIO buffer. Try 64 if playback stays clean.

## Example setup in REAPER 7

If you installed gt2midi in a custom folder, add it under **Preferences → Plug-ins → CLAP** and rescan.

1. Connect your guitar to your interface's instrument input. Create a track, select the corresponding **mono** input, arm the track and turn on input monitoring.
2. Add **CLAP: gt2midi** followed by a software instrument such as SampleTank 4 on the same track. Load a sound on MIDI channel 1.
3. Pick a single string, then mute it. If you hear nothing, turn on **Fixed A4 test**. Any pick above the gate should trigger MIDI note 69. Turn the test off to resume pitch tracking.

For troubleshooting, insert ReaControlMIDI between gt2midi and the instrument and open **Show Log**. In standard tuning, the open strings should produce notes 40, 45, 50, 55, 59 and 64 from low to high.

### Yamaha AG03MK2 example

Use the G input with **GUITAR** selected. Set **STREAMING OUT** to **DRY CH 1-2G** and choose **Yamaha Steinberg USB ASIO** in REAPER. Select **Mono → Input 2** on the track. A stereo 1/2 input sends the mic channel to the detector, which reads only the first channel.

To hear only the software instrument, turn on **MIX MINUS** and leave **Pass DI** off. See the [Yamaha front panel guide](https://manual.yamaha.com/pa/live_streaming/ag03_06/en-US/8410785419.html).

## Plugin editor

Watch **Input**, **Velocity** and **Note** while you play. Input shows the level of the first audio channel. Velocity and Note show the current MIDI output. Drag a slider to adjust it or double-click the track to reset it. Enable **Fixed Velocity** to replace Gain with the fixed value. Tuning, Pass DI and Fixed A4 test are always visible.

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

## Roadmap

Planned features in priority order. None are included in v0.1.0.

- **Pitch bend** — follow bends and slides smoothly while a single note is sounding.
- **Polyphonic tracking** — detect multiple strings at once, starting with two-note intervals and working toward chords.
- **MIDI Polyphonic Expression (MPE)** — bend one note while the other notes in a chord hold their pitch on an MPE-compatible instrument.

## Build from source

Use rustup with the Windows x64 MSVC toolchain and Visual Studio C++ Build Tools. Run these commands in PowerShell from the repository root.

```powershell
cargo test --locked --release
cargo build --locked --release
New-Item -ItemType Directory -Force target/plugins
Copy-Item target/release/gt2midi.dll target/plugins/gt2midi.clap
```

Add `target/plugins` to your DAW's CLAP search path to test a local build. Close the DAW before replacing a loaded plugin.

Run `cargo run --locked --release --example bench` for synthetic tests. Append `-- take.wav` to inspect note events in a mono 48 kHz recording. These tests exclude driver and instrument latency.

For local secret scanning, install [prek](https://github.com/j178/prek) and [Gitleaks](https://github.com/gitleaks/gitleaks) on your PATH. Run `git config --local core.hooksPath .githooks` once after cloning. The hook runs `prek run gitleaks` on staged changes before each commit. To check the full history, run `gitleaks git --redact`.

## Package a Windows release

The project pins Rust 1.101.0 and enables Cargo's path trimming for release builds. Run the following from the repository root on Windows with Python 3.11 or later.

```powershell
python scripts/test_package.py
python scripts/package.py
```

The script builds the Windows x64 plugin, checks the binary and bundled documents for local paths and email addresses, then writes a verified ZIP and SHA-256 checksum to `target/dist`. Only distribute the ZIP produced by a successful run. The checks cover common patterns and cannot detect every kind of personal information.

The **Verify Windows release** workflow runs manually or on a version tag. It uploads the verified files as a workflow artifact for review. Publishing a GitHub Release remains a separate step.

## License

[MIT](LICENSE) © 2026 ryoooo. Third-party components retain their respective licenses.
