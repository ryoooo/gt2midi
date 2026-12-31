# Polyphonic tracking

The plugin can detect up to six distinct pitches from clean mono guitar input at 48 kHz. Single-note mode needs only `gt2midi.clap`.

## Import weights

1. On Windows, place the included `onnxruntime.dll` next to `gt2midi.clap`. On macOS (experimental), keep the entire `gt2midi.clap` bundle intact.
2. Download `gdi2m_torch.pt` using the link in [Maxim Mashkov's reply to gdi2m issue #1](https://github.com/maximmashkov1/gdi2m/issues/1#issuecomment-7773834368) or prepare compatible weights as described below. Use only files you trust.
3. Choose **Import Model** and select the `.pt` file directly. No Python installation or manual conversion is needed.
4. Set **A4** to 440 Hz, turn off **Fixed A4 test** and enable **Polyphonic**. Reopen the project if the host does not reload the plugin automatically.

The plugin builds the streaming graph in memory and runs a silent frame before replacing the saved weights. It stores a copy at `%LOCALAPPDATA%\gt2midi\model.pt` on Windows or `~/Library/Application Support/gt2midi/model.pt` on macOS, shared across projects for the current account. A failed import leaves the previous file intact. Projects do not embed the weights. If you used an earlier ZIP or `.gtmodel` package, import the original `.pt` again.

**Model unavailable** means inference could not start. Check the runtime library and weights, or disable Polyphonic for single notes. **Resets** counts interruptions such as an overloaded inference queue. **Stable frames** only affects single notes.

## Retrained weights

Use the [gdi2m 0.1.0](https://github.com/maximmashkov1/gdi2m/tree/0.1.0) GuitarTranscriber with the original architecture, analysis settings, tensor order and normalization buffers. After training, save the unwrapped model as follows (verified with PyTorch 2.10.0).

```python
import torch

model = model.cpu().float()
state = {k: v.detach().contiguous().clone() for k, v in model.state_dict().items()}
torch.save(state, "custom.pt", pickle_protocol=2)
```

The importer recognizes specific CPU tensor layouts by the digest of the serialized descriptors. The weight values can change. A different serialization layout, even for the same architecture, may be rejected. Use the export above without optimizer state, extra metadata or wrapper prefixes. The limit is 16 MiB. Arbitrary PyTorch programs and other network architectures are unsupported.

Weights are supplied separately. The [author's published weights are MIT-licensed](https://github.com/maximmashkov1/gdi2m/issues/1#issuecomment-7773834368). Training datasets and third-party checkpoints may have different terms.
