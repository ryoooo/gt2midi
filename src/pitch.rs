//! Fixed-window NSDF at 12 kHz. No lookahead or FFT workspace.
use crate::dsp::{SAMPLE_RATE, Settings};

const DECIMATION: usize = 4;
const RATE: f32 = (SAMPLE_RATE / DECIMATION) as f32;
const WINDOW: usize = 64;
pub(crate) const WINDOW_SAMPLES: usize = WINDOW * DECIMATION;
// MIDI 36 at A4=420 Hz needs ~203 lag samples including the search margin.
const HISTORY: usize = 288;

pub(crate) struct Pitch {
    samples: [f32; HISTORY * 2],
    cursor: usize,
    len: usize,
    sum: f32,
}

impl Default for Pitch {
    fn default() -> Self {
        Self {
            samples: [0.; HISTORY * 2],
            cursor: 0,
            len: 0,
            sum: 0.,
        }
    }
}

impl Pitch {
    pub fn clear(&mut self) {
        self.len = 0;
        self.sum = 0.;
    }

    pub fn push(&mut self, x: f32, age: usize) {
        self.sum += x;
        if !age.is_multiple_of(DECIMATION) {
            return;
        }
        let y = self.sum / DECIMATION as f32;
        self.sum = 0.;
        // Mirror each sample so a wrapped analysis window remains contiguous.
        self.samples[self.cursor] = y;
        self.samples[self.cursor + HISTORY] = y;
        self.cursor = (self.cursor + 1) % HISTORY;
        self.len = (self.len + 1).min(HISTORY);
    }

    pub fn estimate(&self, s: Settings, held: Option<u8>) -> Option<u8> {
        let period = RATE / (s.a4 * 2f32.powf((s.min as f32 - 69.) / 12.));
        let end = self
            .len
            .saturating_sub(WINDOW)
            .min((period * 1.06).ceil() as usize);
        let data = &self.samples[self.cursor..self.cursor + HISTORY];
        let start = HISTORY - WINDOW;
        let current = &data[start..];
        let energy = current.iter().map(|x| x * x).sum::<f32>();
        let (mut a, mut b) = (-1., -1.);
        let mut trough = false;
        for lag in 2..=end {
            let previous = &data[start - lag..HISTORY - lag];
            let mut dot = 0.;
            let mut power = energy;
            for (&x, &y) in current.iter().zip(previous) {
                dot += x * y;
                power += y * y;
            }
            let c = 2. * dot / (power + 1e-12);
            trough |= c < 0.;
            // First strong local maximum after a negative lobe, with parabolic refinement.
            if trough && b > 0.93 && b > a && b >= c {
                let t = (lag - 1) as f32 + 0.5 * (a - c) / (a - 2. * b + c);
                let pitch = 69. + 12. * (RATE / t / s.a4).log2();
                // Allow 10 cents of drift past the boundary on a sustained note.
                if let Some(note) = held
                    && (pitch - note as f32).abs() < 0.6
                {
                    return Some(note);
                }
                let note = pitch.round() as u8;
                return (s.min..=s.max).contains(&note).then_some(note);
            }
            (a, b) = (b, c);
        }
        None
    }
}
