//! Load CPU state dictionaries without executing pickle or shipping weights.
// Adapted from https://github.com/maximmashkov1/gdi2m/tree/0.1.0
// Copyright (c) 2026 Maxim Mashkov. MIT, see scripts/licenses/gdi2m.txt.

use super::{HOP, Result};
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Read},
    sync::Arc,
};

// These hashes cover only Python's tensor descriptors (keys, shapes, strides,
// storage IDs), never the tensor bytes. Unknown pickle programs are not run.
const DESCRIPTORS: [&str; 4] = [
    "fa3ba4688a40d390408aa9b2359e111c1f7c05958d5fe777e917bc3f72e0fbd3", // upstream
    "3254a3c79e8faf03cb5e842dc8b1510b0023240faa763aa8db2c373a3a35be70", // dict
    "e363e1b1d07087c6df7f0fd060073ee7d43f52e42fd0b2dba68e30af189e9227", // OrderedDict
    "d5b68f0889d71f14d652699a7ed303ba2cfccd51b130b67f7c3466deadc68228", // {model: OrderedDict}
];

pub(super) struct Network {
    pub graph: Vec<u8>,
    pub states: Vec<Vec<usize>>,
    pub front: Front,
}

pub(super) fn load(data: &[u8]) -> Result<Network> {
    let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
    let root = zip
        .file_names()
        .find_map(|s| s.strip_suffix("/data.pkl"))
        .filter(|s| !s.contains('/'))
        .ok_or("expected PyTorch checkpoint")?
        .to_owned();
    let mut read = |name: &str, max: usize| -> Result<Vec<u8>> {
        let file = zip.by_name(&format!("{root}/{name}"))?;
        if file.size() > max as u64 {
            return Err("oversized tensor".into());
        }
        let mut bytes = Vec::new();
        file.take(max as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > max {
            return Err("oversized tensor".into());
        }
        Ok(bytes)
    };
    let id = format!("{:x}", Sha256::digest(read("data.pkl", 65536)?));
    if !DESCRIPTORS.contains(&id.as_str()) || read("byteorder", 6)? != b"little" {
        return Err("unsupported gdi2m state dictionary".into());
    }
    let mut layout: serde_json::Value = serde_json::from_str(include_str!("gdi2m.json"))?;
    let sizes: Vec<usize> = serde_json::from_value(layout["sizes"].take())?;
    let slots: Vec<[usize; 2]> = serde_json::from_value(layout["slots"].take())?;
    let states = serde_json::from_value(layout["states"].take())?;
    let mut tensors = Vec::new();
    for (i, size) in sizes.into_iter().enumerate() {
        let bytes = read(&format!("data/{i}"), size)?;
        if bytes.len() != size {
            return Err("wrong tensor size".into());
        }
        match i {
            10 | 11 => {
                if bytes
                    .chunks_exact(8)
                    .any(|x| !(0..256).contains(&i64::from_le_bytes(x.try_into().unwrap())))
                {
                    return Err("invalid harmonic index".into());
                }
            }
            44 | 65 => {} // Relative indices are calculated below.
            _ if floats(&bytes).any(|v| !v.is_finite()) => return Err("non-finite weights".into()),
            _ => {}
        }
        tensors.push(bytes);
    }
    let front = Front::new(&tensors)?;
    // Insert the user's tensors into the weight-free opset 17 graph generated
    // by scripts/gdi2m_graph.py. Mirror the exporter's folded transformations.
    let template = include_bytes!("gdi2m.graph");
    let mut graph = Vec::with_capacity(9517087);
    let mut start = 0;
    for [offset, i] in slots {
        graph.extend_from_slice(&template[start..offset]);
        start = offset;
        let t = &tensors[i];
        match i {
            4 | 9 => {
                let cols = if i == 4 { 256 } else { 11 };
                for c in 0..cols {
                    for row in t.chunks_exact(cols * 4) {
                        graph.extend_from_slice(&row[c * 4..c * 4 + 4]);
                    }
                }
            }
            43 | 64 => {
                let n = if i == 43 { 128 } else { 64 };
                for group in t.chunks_exact(4 * (2 * n - 1)) {
                    for row in (0..n).rev() {
                        graph.extend_from_slice(&group[4 * row..4 * (row + n)]);
                    }
                }
            }
            101..=103 => {
                // PyTorch GRU reset/update/new -> ONNX update/reset/new.
                for part in &tensors[i..=if i == 103 { 104 } else { i }] {
                    let k = part.len() / 3;
                    graph.extend_from_slice(&part[k..2 * k]);
                    graph.extend_from_slice(&part[..k]);
                    graph.extend_from_slice(&part[2 * k..]);
                }
            }
            _ => graph.extend_from_slice(t),
        }
    }
    graph.extend_from_slice(&template[start..]);
    Ok(Network {
        graph,
        states,
        front,
    })
}

fn floats(bytes: &[u8]) -> impl Iterator<Item = f32> + '_ {
    bytes
        .chunks_exact(4)
        .map(|x| f32::from_le_bytes(x.try_into().unwrap()))
}
struct Band {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    buf: Vec<Complex32>,
    scratch: Vec<Complex32>,
    rows: Vec<(usize, Vec<f32>)>,
}
pub(super) struct Front {
    pub(super) history: [f32; 2048],
    bands: Vec<Band>,
    eps: f32,
}
impl Front {
    fn new(tensors: &[Vec<u8>]) -> Result<Self> {
        let mut bands = Vec::new();
        let mut planner = FftPlanner::new();
        for i in [5, 7] {
            let window: Vec<_> = floats(&tensors[i]).collect();
            let n = window.len();
            let mut rows = Vec::new();
            for row in tensors[i + 1].chunks_exact(4 * (n / 2 + 1)) {
                let values: Vec<_> = floats(row).collect();
                let first = values.iter().position(|&x| x != 0.).ok_or("empty filter")?;
                let last = values.iter().rposition(|&x| x != 0.).unwrap();
                rows.push((first, values[first..=last].to_vec()));
            }
            let fft = planner.plan_fft_forward(n);
            let scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
            bands.push(Band {
                fft,
                window,
                rows,
                buf: vec![Complex32::default(); n],
                scratch,
            });
        }
        Ok(Self {
            history: [0.; 2048],
            bands,
            eps: 1e-6,
        })
    }
    pub(super) fn features(&mut self, x: &[f32; HOP]) -> Vec<f32> {
        self.history.copy_within(HOP.., 0);
        self.history[2048 - HOP..].copy_from_slice(x);
        let mut result = Vec::with_capacity(512);
        for b in &mut self.bands {
            let tail = &self.history[2048 - b.window.len()..];
            for ((v, w), s) in b.buf.iter_mut().zip(&b.window).zip(tail) {
                *v = Complex32::new(w * s, 0.);
            }
            b.fft.process_with_scratch(&mut b.buf, &mut b.scratch);
            for &(i, ref weights) in &b.rows {
                let power = weights
                    .iter()
                    .zip(&b.buf[i..])
                    .map(|(w, v)| w * v.norm_sqr())
                    .sum::<f32>();
                result.push((power + self.eps).ln());
            }
        }
        result
    }
}

#[test]
#[ignore = "requires upstream gdi2m_torch.pt"]
fn reference_graph_matches_export() {
    let pt = std::fs::read("target/gdi2m-0.1.0/gdi2m_torch.pt").unwrap();
    let net = load(&pt).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(net.graph)),
        "84d06687350dd5fc1e971310767f99543697224b1941471628ce60ea7cac7454"
    );
}
