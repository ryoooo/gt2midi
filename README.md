# gt2midi

[![Verify releases](https://github.com/ryoooo/gt2midi/actions/workflows/package.yml/badge.svg?branch=main)](https://github.com/ryoooo/gt2midi/actions/workflows/package.yml)

gt2midi is a CLAP plugin that turns your electric guitar playing into MIDI in real time. Feed it a clean mono signal from your audio interface and route its MIDI output to a software instrument in your DAW. You don't need a special pickup or a virtual MIDI driver.

By default, gt2midi tracks one note at a time using lightweight DSP. How hard you pick determines the MIDI velocity. Single-note tracking works without a model.

Bend and chord tracking are experimental.

- [Mono pitch bend](#mono-pitch-bend-experimental) follows bends and vibrato on a single note. MPE isn't supported.
- **Poly** uses a CNN-GRU neural network to detect up to six distinct pitches at once. [Download the model weights separately](POLYPHONIC.md#import-weights).

gt2midi is written in Rust and runs at 48 kHz on Windows x64 and Apple Silicon Macs (experimental). Inference runs locally on your CPU, so you can play offline without a GPU or Python.

Thanks to Maxim Mashkov for [gdi2m](https://github.com/maximmashkov1/gdi2m/tree/0.1.0). Its feature extraction, streaming graph and note detection logic power polyphonic tracking. Both the [gdi2m code](https://github.com/maximmashkov1/gdi2m/blob/0.1.0/LICENSE) and the [author's published weights](https://github.com/maximmashkov1/gdi2m/issues/1#issuecomment-7773834368) are MIT-licensed (© 2026 Maxim Mashkov).

We've tested gt2midi in REAPER 7 on Windows 11 x64. Other DAWs may work if they can load CLAP audio effects and route MIDI from an effect to a software instrument. We haven't tested other hosts.

![gt2midi in REAPER displaying E2 and MIDI note 040](assets/editor.png)

## Installation

Each platform comes with one plugin for both modes. It starts in single-note mode. Once you've imported the model weights, select **Poly** to track chords.

### Windows x64

1. Open [Releases](https://github.com/ryoooo/gt2midi/releases) and extract the Windows x64 ZIP.
2. Place `gt2midi.clap` in a folder your DAW scans for CLAP plugins, then rescan. This is the only file needed for single-note tracking.
3. Set your audio device to **48 kHz**. Start with a 128-sample ASIO buffer. Try 64 if playback stays clean.

### Optional polyphonic tracking (Windows, experimental)

The Windows ZIP includes ONNX Runtime. You'll need to get the [model weights separately](POLYPHONIC.md). You don't need Python.

1. Copy the included `onnxruntime.dll` into the same folder as `gt2midi.clap`.
2. In gt2midi, choose **Import Model** and select the author's `gdi2m_torch.pt` or compatible weights retrained with the same architecture.
3. Set **A4** to 440 Hz, turn off **Fixed A4 test** and select **Poly**.

### Apple Silicon (experimental, macOS 14 or later)

1. Download the `macos-arm64` ZIP from [Releases](https://github.com/ryoooo/gt2midi/releases) and extract it.
2. Copy the entire `gt2midi.clap` bundle to `~/Library/Audio/Plug-Ins/CLAP/`. It includes ONNX Runtime 1.32.0. For chord detection, [import the model weights](POLYPHONIC.md#import-weights).
3. Run REAPER natively on Apple Silicon, rescan plugins and set your audio device to **48 kHz**.

The plugin is ad-hoc signed and has not been notarized by Apple. macOS may block it from loading. Intel Macs and Rosetta are unsupported.

**We haven't tested this build in REAPER on a Mac yet.** If you try it, please [report your results in issue #13](https://github.com/ryoooo/gt2midi/issues/13). Include your Mac's chip, your macOS and REAPER versions, and whether scanning, single-note tracking, model import and chord detection worked. If anything failed, include the error message.

## Example setup in REAPER 7

We tested single-note tracking at 48 kHz with **gt2midi → ReaControlMIDI → SampleTank 4**. SampleTank 4 played the notes. We used ReaControlMIDI to check the MIDI events.

If you installed gt2midi in a custom folder, add it under **Preferences → Plug-ins → CLAP** and rescan.

1. Plug your guitar into the instrument input on your audio interface.
2. Create a track and select the matching **mono** input. Arm the track and turn on input monitoring.
3. Add **CLAP: gt2midi** to the track, then add a software instrument such as SampleTank 4 after it. Load a sound on MIDI channel 1.
4. Pick one string, then mute it.

If you hear nothing, turn on **Fixed A4 test**. Any pick above the gate should trigger MIDI note 69. Turn the test off to resume pitch tracking.

For troubleshooting, insert ReaControlMIDI between gt2midi and the instrument and open **Show Log**. In standard tuning, the open strings should produce notes 40, 45, 50, 55, 59 and 64 from low to high.

### Yamaha AG03MK2 example

Plug your guitar into the G input and select **GUITAR**. Set **STREAMING OUT** to **DRY CH 1-2G**.

In REAPER, choose **Yamaha Steinberg USB ASIO** and set the track input to **Mono → Input 2**. With stereo 1/2, gt2midi listens to the mic because it reads only the first channel.

To hear only the software instrument, turn on **MIX MINUS** and leave **Pass DI** off. See the [Yamaha front panel guide](https://manual.yamaha.com/pa/live_streaming/ag03_06/en-US/8410785419.html).

## Plugin editor

- **Input** shows the level on the first audio channel.
- **Velocity** shows the most recent Note On velocity while at least one note is held.
- **MIDI Out** shows the name and MIDI number of a single note or up to six note names for a chord.

Drag a knob or numeric field up or right to increase its value. Hold Shift for fine adjustment or double-click to reset. Enable **Fixed Velocity** to replace Gain with the fixed value. Tuning, Pass DI and Fixed A4 test are always visible.

## Adjust tracking

| Control | Default | What to change |
| --- | --- | --- |
| Gate | −44 dBFS | Lower it for softer picking. Raise it if idle noise triggers notes. |
| Low MIDI / High MIDI | 40 / 88 | Set the lowest and highest notes to detect. For drop D, set Low MIDI to 38. |
| A4 | 440 Hz | Match your reference tuning. |
| Stable frames | 2 | In single-note mode, require more consecutive pitch estimates for stability. Each extra frame adds about 1 ms. |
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

### Mono pitch bend (experimental)

Turn on **Pitch Bend** (off by default) and set **Bend Range** to match your instrument. The range is ±1–12 semitones and defaults to ±2. Use a dedicated MIDI channel. gt2midi sends 14-bit pitch bends on channel 1 and leaves the instrument's range unchanged. Changing the range or switching pitch bend on or off ends the current note.

**Articulation** defaults to 40%. Move it toward **Bend** for vibrato, slides and string bends, or toward **Retrigger** for hammer-ons and pull-offs. The detector can mistake a fast bend for a hammer-on. If that triggers another attack, try a lower value.

If the pitch settles beyond the bend range, gt2midi starts a new note within the allowed MIDI range. Polyphonic mode and **Fixed A4 test** bypass the pitch bend controls.

Tracking can be uneven, especially during subtle vibrato or as a note fades. If the pitch wobbles or notes retrigger unexpectedly, turn off **Pitch Bend** to resume regular single-note tracking.

## Roadmap

1. Improve chord detection accuracy and attack timing in experimental polyphonic mode.
2. Add MIDI Polyphonic Expression (MPE) so you can bend one note in a chord while the others hold their pitch on an MPE-compatible instrument.

## Build from source

Use rustup with the Windows x64 MSVC toolchain and Visual Studio C++ Build Tools. Run these commands in PowerShell from the repository root.

```powershell
cargo test --locked --release
cargo build --locked --release
New-Item -ItemType Directory -Force target/plugins
Copy-Item target/release/gt2midi.dll target/plugins/gt2midi.clap
```

The default build supports both modes. For chord tracking on Windows, place the matching `onnxruntime.dll` from the release ZIP next to `gt2midi.clap` and import the weights as described above. The Windows packaging script includes the runtime automatically.

For development only, use `cargo test --locked --release --no-default-features` to test single-note tracking without the polyphonic dependencies.

Add `target/plugins` to your DAW's CLAP search path to test a local build. Close the DAW before replacing a loaded plugin.

Run `cargo run --locked --release --example bench` for synthetic tests. Append `-- take.wav` to inspect note events in a mono 48 kHz recording. These tests exclude driver and instrument latency.

For local secret scanning, install [prek](https://github.com/j178/prek) and [Gitleaks](https://github.com/gitleaks/gitleaks) on your PATH. Run `git config --local core.hooksPath .githooks` once after cloning. The hook runs `prek run gitleaks` on staged changes before each commit. To check the full history, run `gitleaks git --redact`.

## Package a macOS release

Run these commands on an Apple Silicon Mac with Xcode Command Line Tools, rustup and Python 3.13.

```sh
rustup target add aarch64-apple-darwin
python3 scripts/package_macos.py
python3 scripts/validate_clap.py
```

The script downloads the SHA-256-pinned arm64 ONNX Runtime archive from Microsoft. It checks both binaries for arm64, verifies the signature and loads the native CLAP entry from the extracted bundle. It then writes the ZIP and SHA-256 checksum to `target/dist`.

## Package a Windows release

The project pins Rust 1.101.0 and enables Cargo's path trimming for release builds. Run the following from the repository root on Windows with Python 3.11 or later.

```powershell
python scripts/test_package.py
python scripts/package.py
python scripts/validate_clap.py
```

The release script enables `polyphonic`, downloads the pinned Windows CPU wheel from PyPI and verifies its SHA-256. It bundles the runtime DLL and notices, checks project files for local paths and email addresses, and writes a ZIP and SHA-256 checksum to `target/dist`. Only distribute the ZIP produced by a successful run. The checks cover common patterns and cannot detect every kind of personal information.

The **Verify releases** workflow runs on pull requests, pushes to `main`, version tags and manual runs. Only tag and manual runs upload the verified files for review. The workflow doesn't publish a GitHub Release.

## Validation

GitHub Actions runs [clap-validator 0.4.1](https://github.com/free-audio/clap-validator/releases/tag/0.4.1) on the plugin extracted from each release ZIP. The script sets the host rate to 48 kHz and excludes `process-varying-sample-rates`.

| Platform | Passed | Failed | Warnings | Skipped |
|---|---:|---:|---:|---:|
| Windows x64 | 32 | 0 | 0 | 11 |
| macOS Apple Silicon | 33 | 0 | 0 | 10 |

These [CI results](https://github.com/ryoooo/gt2midi/actions/runs/52872235126) cover plugin validation without model weights. They do not measure tracking accuracy or latency in a DAW.

## License

[MIT](LICENSE) © 2026 ryoooo. Third-party components retain their respective licenses. See `THIRD-PARTY-NOTICES.txt` and the `licenses` folder in each release ZIP.
