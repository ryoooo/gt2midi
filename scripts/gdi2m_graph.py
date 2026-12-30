"""Regenerate the weight-free streaming graph from the reference opset 17 export.

Derived from https://github.com/maximmashkov1/gdi2m/tree/0.1.0
Copyright (c) 2026 Maxim Mashkov. MIT, see licenses/gdi2m.txt.
Only maintainers updating the graph need the reference files.
"""

import hashlib
import json
import sys
import zipfile
from pathlib import Path


def verified(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"Unexpected reference file: {path}")
    return data


def transpose(data, columns):
    return b"".join(
        data[i : i + 4]
        for c in range(columns)
        for i in range(c * 4, len(data), 4 * columns)
    )


def main(root):
    verified(
        root / "gdi2m_torch.pt",
        "f9ee17749d563e567254caae51ea8f7233f354a440cbc90ac254f01627e10898",
    )
    model = verified(
        root / "pt17/gdi2m.onnx",
        "84d06687350dd5fc1e971310767f99543697224b1941471628ce60ea7cac7454",
    )
    meta = verified(
        root / "pt17/gdi2m.json",
        "700ffc539c264a88e4dc2b55db35588a6a757f305b16b5e5af4f503ca6c79aa9",
    )
    with zipfile.ZipFile(root / "gdi2m_torch.pt") as archive:
        raw = [archive.read(f"gdi2m_torch/data/{i}") for i in range(107)]

    # Reproduce the exporter's constant folding to locate every initializer.
    tensors = dict(enumerate(raw))
    for i in (5, 6, 7, 8, 44, 65):
        del tensors[i]
    tensors[4] = transpose(raw[4], 256)
    tensors[9] = transpose(raw[9], 11)
    for i, n in [(43, 128), (64, 64)]:
        tensors[i] = b"".join(
            raw[i][j : j + 4 * n]
            for g in range(8)
            for r in range(n)
            for j in [4 * (g * (2 * n - 1) + n - 1 - r)]
        )
    for i in range(101, 105):
        k = len(raw[i]) // 3
        tensors[i] = raw[i][k : 2 * k] + raw[i][:k] + raw[i][2 * k :]
    tensors[103] += tensors.pop(104)
    spans = []
    for i, data in tensors.items():
        start = model.index(data)
        if model.find(data, start + 1) >= 0:
            raise ValueError(f"Ambiguous initializer {i}")
        spans.append((start, i, len(data)))
    graph = bytearray()
    slots = []
    end = 0
    for start, i, size in sorted(spans):
        if start < end:
            raise ValueError("Overlapping tensors")
        graph.extend(model[end:start])
        slots.append([len(graph), i])
        end = start + size
    graph.extend(model[end:])
    if len(slots) != 100 or len(graph) > 200000:
        raise ValueError("Unexpected graph layout")
    out = Path(__file__).resolve().parents[1] / "src"
    (out / "gdi2m.graph").write_bytes(graph)
    layout = {
        "sizes": list(map(len, raw)),
        "slots": slots,
        "states": json.loads(meta)["state_shapes"],
    }
    (out / "gdi2m.json").write_text(json.dumps(layout) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
