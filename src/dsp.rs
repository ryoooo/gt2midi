//! Mono, 48 kHz. Times are measured at the newest observed input sample.
pub(crate) const DEFAULT_GATE_DB: f32 = -44.;

#[derive(Clone, Copy)]
pub struct Settings {
    pub threshold: f32,
    pub min: u8,
    pub max: u8,
    pub a4: f32,
    pub confirmations: u8,
    pub polyphonic: bool,
    pub probe: bool,
    pub bend_range: u8, // zero disables pitch bend
    pub articulation: f32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            threshold: 10f32.powf(DEFAULT_GATE_DB / 20.),
            min: 40,
            max: 88,
            a4: 440.,
            confirmations: 2,
            polyphonic: false,
            probe: false,
            bend_range: 0,
            articulation: 0.4,
        }
    }
}

use crate::pitch::{Pitch, WINDOW_SAMPLES};

pub const SAMPLE_RATE: usize = 48_000;
const MS: usize = SAMPLE_RATE / 1000;
const FAST_RELEASE: usize = 10 * MS;
const RELEASE: usize = 30 * MS;
const REPICK_GAP: usize = 15 * MS;
const MIN_ATTACK_INTERVAL: usize = 50 * MS;
const PITCH_TIMEOUT: usize = 60 * MS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    PitchBend { value: u16 },
    On { id: i32, note: u8, velocity: f32 },
    Off { id: i32, note: u8 },
}

#[derive(Clone, Copy)]
struct Voice {
    id: i32,
    note: u8,
    velocity: f32,
}

// Millisecond peak history shared by note and bend decisions.
struct Envelope {
    peaks: [f32; 50],
    index: usize,
    long: f32,
}
impl Default for Envelope {
    fn default() -> Self {
        Self {
            peaks: [0.; 50],
            index: 0,
            long: 0.,
        }
    }
}
impl Envelope {
    fn push(&mut self, level: f32, age: usize) {
        if age.is_multiple_of(MS) {
            self.long = self.peak(50);
            self.index = (self.index + 1) % 50;
            self.peaks[self.index] = 0.;
        }
        self.peaks[self.index] = self.peaks[self.index].max(level);
    }
    fn peak(&self, n: usize) -> f32 {
        (0..n)
            .map(|i| self.peaks[(50 + self.index - i) % 50])
            .fold(0., f32::max)
    }
}
#[derive(Default)]
struct Tracker {
    envelope: Envelope,
    releasing: bool,
    last_pitch: f32,
    bend: crate::bend::Bend,
    pitch: Pitch,
    age: usize,
    quiet: usize,
    dropped: usize,
    release_level: f32,
    residual_peak: f32,
    peak: f32,
    tail_threshold: f32,
    candidate: Option<u8>,
    matches: u8,
    since_pitch: usize,
    below_gate: usize,
    repick: bool,
}

enum Change {
    Bend,
    Start(u8, f32),
    Stop,
}

impl Tracker {
    fn restart(&mut self, repick: bool) {
        self.pitch.clear();
        self.envelope = Envelope::default();
        self.releasing = false;
        self.age = 0;
        self.dropped = 0;
        self.residual_peak = 0.;
        self.quiet = 0;
        self.peak = 0.;
        self.matches = 0;
        self.candidate = None;
        self.below_gate = 0;
        if !repick {
            self.since_pitch = 0;
        }
        self.repick = repick;
    }

    fn step(&mut self, x: f32, s: Settings, active: Option<u8>) -> Option<Change> {
        let level = x.abs();
        if self.age == 0 {
            // Wait for a fresh attack above the residual vibration after a mute.
            if level < s.threshold {
                self.below_gate = self.below_gate.saturating_add(1);
                self.residual_peak *= 0.999;
                if self.below_gate >= FAST_RELEASE || self.residual_peak < s.threshold * 0.5 {
                    self.residual_peak = 0.;
                }
                return None;
            }
            self.below_gate = 0;
            if level < self.residual_peak * 2. {
                self.residual_peak = (self.residual_peak * 0.999).max(level);
                return None;
            }
            self.residual_peak = 0.;
        }
        if level < s.threshold * 0.45 {
            self.quiet += 1;
            if self.quiet >= RELEASE {
                self.restart(false);
                return Some(Change::Stop);
            }
        } else {
            let attack =
                self.quiet >= REPICK_GAP || (level > self.peak * 2.5 && level > s.threshold);
            if self.age > MIN_ATTACK_INTERVAL && attack {
                self.restart(true);
            }
            self.quiet = 0;
        }
        self.below_gate = if level >= s.threshold {
            0
        } else {
            self.below_gate.saturating_add(1)
        };
        // A new attack restarts analysis, but does not buy the held note more time.
        if active.is_some() {
            self.since_pitch += 1;
            // A fret release can leave quiet string vibration or unpitched contact noise.
            // Compare to the decaying peak so a slow fade keeps its sustain.
            // Hold the reference for the 10 ms release window. Otherwise the
            // decaying peak can fall below a ringing overtone before Note Off.
            if self.dropped == 0 {
                self.release_level = self.peak.max(self.envelope.long) * 0.45;
            }
            if level < self.release_level {
                self.dropped += 1;
                self.residual_peak = self.residual_peak.max(level);
                if self.dropped >= FAST_RELEASE {
                    // A released string can still have a clear pitch above the gate.
                    let residual = self.residual_peak;
                    self.restart(false);
                    self.residual_peak = residual;
                    return Some(Change::Stop);
                }
            } else {
                self.dropped = 0;
                self.residual_peak = 0.;
            }
        }
        self.peak = level.max(self.peak * 0.999);
        self.envelope.push(level, self.age);
        self.age += 1;
        if !s.probe {
            self.pitch.push(x, self.age);
        }
        if !self.age.is_multiple_of(MS) && self.since_pitch < PITCH_TIMEOUT {
            return None;
        }
        // Do not turn a dying fundamental into a bend or another note
        // while waiting for the release decision.
        if self.dropped >= 3 * MS {
            self.matches = 0;
            return None;
        }
        // Below the gate, only the held pitch can sustain the note.
        let below_gate = self.below_gate >= WINDOW_SAMPLES;
        let held = active.filter(|_| !self.repick);
        let result = if self.quiet >= MS || (below_gate && held.is_none()) {
            None
        } else if s.probe {
            Some((69, 69.))
        } else {
            self.pitch.estimate(s, held)
        }
        .filter(|&(note, _)| !below_gate || held == Some(note));
        let pitch = result.map_or(0., |x| x.1);
        let result = result.map(|x| x.0);
        if self.candidate != result {
            self.candidate = result;
            self.matches = 0;
        }
        let Some(note) = result else {
            if self.since_pitch >= PITCH_TIMEOUT {
                self.restart(false);
                return Some(Change::Stop);
            }
            return None;
        };
        self.since_pitch = 0;
        let vibrato = s.bend_range > 0
            && !below_gate
            && held.is_some_and(|key| {
                self.bend.vibrato(pitch - key as f32, self.age / MS) && key == note
            });
        // Keep small pitch drifts in a fading tail from starting new notes.
        if self.age >= 250 * MS && self.peak < self.tail_threshold {
            // A 6 dB recovery lets a soft pick through even below the original threshold.
            self.tail_threshold = self.tail_threshold.min(self.peak * 2.);
            if !vibrato && held.is_some_and(|key| key.abs_diff(note) <= 2.max(s.bend_range)) {
                self.matches = 0;
                return None;
            }
        }
        if let Some(key) = held {
            let recent = self.envelope.peak(5);
            let reference = self.envelope.long;
            // Require a steeper decline for continuous bends than for jumps.
            // The short window can still include a pre-release peak.
            let jump = key != note && (s.bend_range == 0 || (pitch - self.last_pitch).abs() > 0.4);
            let harmonic = matches!(note.checked_sub(key), Some(12 | 19))
                && recent < reference * 0.98
                && self.pitch.supports_held_period(key, s.a4);
            let falling = recent < reference * 0.96;
            self.releasing = harmonic
                || falling
                    && (jump
                        || (pitch - self.last_pitch).abs() > 0.06
                        || recent < reference * 0.72
                        || recent < self.envelope.peak(15) * 0.94
                        || (self.releasing && recent < reference * 0.85));
            if self.releasing {
                self.matches = 0;
                return None;
            }
            // Confirm abrupt legato changes across a full envelope window.
            // A new attack bypasses this path, as does a continuous bend.
            if jump && self.matches < 6 {
                self.matches += 1;
                return None;
            }
        }
        self.last_pitch = pitch;
        if s.bend_range > 0
            && let Some(key) = held
        {
            if below_gate {
                return None;
            }
            if !self
                .bend
                .retrigger(pitch, key, s.bend_range, s.articulation)
            {
                return self
                    .bend
                    .update(pitch - key as f32, s.bend_range, self.age / MS)
                    .then_some(Change::Bend);
            }
        }
        self.matches = self.matches.saturating_add(1);
        if self.matches < s.confirmations || (active == Some(note) && !self.repick) {
            return None;
        }
        if s.bend_range > 0 {
            self.bend.start(pitch, note, s.bend_range, self.age / MS);
        }
        self.repick = false;
        self.tail_threshold = self.peak * 0.125; // 18 dB below the onset
        // Lift soft and medium strikes without lowering the saturation point.
        let v = (self.peak * 2.).sqrt().clamp(0.05, 1.);
        let velocity = v + 0.5 * v * (1. - v);
        Some(Change::Start(note, velocity))
    }
}

#[derive(Default)]
pub struct Engine {
    #[cfg(feature = "polyphonic")]
    worker: Option<crate::model::Worker>,
    #[cfg(feature = "polyphonic")]
    pub(crate) neural: bool,
    #[cfg(feature = "polyphonic")]
    pub(crate) overruns: u32,
    tracker: Tracker,
    bend_range: u8,
    sent_bend: Option<u16>,
    next_id: i32,
    wanted: [Option<Voice>; 6],
    mode: bool,
    range: (u8, u8),
    sent: [Option<Voice>; 6],
    probe: bool,
}

impl Engine {
    #[cfg(feature = "polyphonic")]
    pub fn attach_model(
        &mut self,
        root: &std::path::Path,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.detach_model();
        self.start_model(root, 2048)
    }
    #[cfg(feature = "polyphonic")]
    pub(crate) fn detach_model(&mut self) {
        self.worker = None;
        self.neural = false;
        self.overruns = 0;
        self.reset();
    }
    #[cfg(feature = "polyphonic")]
    pub(crate) fn start_model(
        &mut self,
        root: &std::path::Path,
        max_block: usize,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.worker = Some(crate::model::Worker::start(root, max_block)?);
        Ok(())
    }
    #[cfg(feature = "polyphonic")]
    fn recover_overrun(&mut self, blocked: bool, send: &mut impl FnMut(u32, Event) -> bool) {
        self.overruns = self.overruns.saturating_add(1);
        self.reset();
        if !blocked {
            self.deliver(0, send);
        }
    }
    #[cfg(feature = "polyphonic")]
    fn infer(&mut self, input: &[f32], s: Settings, mut send: impl FnMut(u32, Event) -> bool) {
        if input.is_empty() {
            return;
        }
        // Consume all batches ready at block start. A rejected event still
        // stops delivery for this block, but not desired-state updates.
        let mut blocked = false;
        for batch in 0..self.worker.as_ref().unwrap().capacity() {
            match self.worker.as_ref().unwrap().poll() {
                Err(()) => return self.recover_overrun(blocked, &mut send),
                Ok(None) => {
                    if batch == 0 {
                        blocked = !self.deliver(0, &mut send);
                    }
                    break;
                }
                Ok(Some(changes)) => {
                    for (note, on, peak) in changes {
                        if note == 0 {
                            break;
                        }
                        if !on {
                            for slot in &mut self.wanted {
                                if slot.is_some_and(|v| v.note == note) {
                                    *slot = None;
                                }
                            }
                        } else if (s.min..=s.max).contains(&note)
                            && peak >= s.threshold
                            && let Some(slot) = self.wanted.iter_mut().find(|v| v.is_none())
                        {
                            *slot = Some(Voice {
                                id: self.next_id,
                                note,
                                velocity: (peak * 2.).sqrt().clamp(0.05, 1.),
                            });
                            self.next_id = self.next_id.checked_add(1).unwrap_or(0);
                        }
                    }
                    if !blocked {
                        blocked = !self.deliver(0, &mut send);
                    }
                }
            }
        }
        let worker = self.worker.as_mut().unwrap();
        for &v in input {
            if !worker.push(if v.is_finite() { v } else { 0. }) {
                return self.recover_overrun(blocked, &mut send);
            }
        }
    }
    /// Preserve the last accepted note so the next nonempty block can release it.
    pub fn reset(&mut self) {
        self.tracker.restart(false);
        self.wanted.fill(None);
        #[cfg(feature = "polyphonic")]
        if let Some(w) = self.worker.as_mut() {
            w.reset();
        }
    }

    /// Offsets are relative to this block. A rejected event stops delivery for
    /// this block only. Analysis continues, retaining the latest desired voice.
    pub fn process(
        &mut self,
        input: &[f32],
        s: Settings,
        mut send: impl FnMut(u32, Event) -> bool,
    ) {
        let mode = s.polyphonic && !s.probe;
        let mut s = s;
        s.bend_range = if mode || s.probe {
            0
        } else {
            s.bend_range.min(12)
        };
        if self.bend_range != s.bend_range {
            self.reset();
            self.bend_range = s.bend_range;
        }
        if self.probe != s.probe
            || self.mode != mode
            || (mode && self.range != (s.min, s.max))
            || (!s.probe
                && self
                    .wanted
                    .iter()
                    .flatten()
                    .any(|v| !(s.min..=s.max).contains(&v.note)))
        {
            self.reset();
        }
        self.range = (s.min, s.max);
        self.mode = mode;
        self.probe = s.probe;
        #[cfg(feature = "polyphonic")]
        {
            // Keep a stopped worker until reactivation so the audio thread never joins it.
            let neural = mode
                && s.a4 == 440.
                && self
                    .worker
                    .as_ref()
                    .is_some_and(crate::model::Worker::running);
            if self.neural != neural {
                self.reset();
                self.neural = neural;
            }
            if neural {
                return self.infer(input, s, send);
            }
        }
        // A requested chord mode must never run the single-note tracker.
        if mode {
            if !input.is_empty() {
                self.deliver(0, &mut send);
            }
            return;
        }
        let mut blocked = false;
        for (i, &x) in input.iter().enumerate() {
            let x = if x.is_finite() { x } else { 0. };
            let change = self.tracker.step(x, s, self.wanted[0].map(|v| v.note));
            match change {
                Some(Change::Start(note, velocity)) => {
                    let id = self.next_id;
                    self.next_id = id.checked_add(1).unwrap_or(0);
                    self.wanted[0] = Some(Voice { id, note, velocity });
                }
                Some(Change::Bend) => {}
                Some(Change::Stop) => self.wanted[0] = None,
                None if i != 0 => continue,
                None => {} // Retry outstanding events at the start of a block.
            }
            if !blocked {
                blocked = !self.deliver(i as u32, &mut send);
            }
        }
    }

    fn deliver(&mut self, offset: u32, send: &mut impl FnMut(u32, Event) -> bool) -> bool {
        for slot in &mut self.sent {
            if let Some(Voice { id, note, .. }) = *slot
                && !self.wanted.iter().flatten().any(|v| v.id == id)
            {
                if !send(offset, Event::Off { id, note }) {
                    return false;
                }
                *slot = None;
            }
        }
        let center = crate::bend::CENTER;
        if self.sent.iter().all(Option::is_none) && self.sent_bend.is_some() {
            if !send(offset, Event::PitchBend { value: center }) {
                return false;
            }
            self.sent_bend = None;
        }
        if self.bend_range > 0 && self.wanted[0].is_some() {
            let value = self.tracker.bend.value.unwrap_or(center);
            if self.sent_bend.unwrap_or(center) != value {
                if !send(offset, Event::PitchBend { value }) {
                    return false;
                }
                self.sent_bend = (value != center).then_some(value);
            }
        }
        for &v in self.wanted.iter().flatten() {
            if self.sent.iter().flatten().any(|w| w.id == v.id) {
                continue;
            }
            let Voice { id, note, velocity } = v;
            if !send(offset, Event::On { id, note, velocity }) {
                return false;
            }
            if let Some(slot) = self.sent.iter_mut().find(|v| v.is_none()) {
                *slot = Some(v);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "polyphonic")]
    #[test]
    fn gate_uses_raw_peak_and_stopped_worker_releases_once() {
        let mut e = Engine {
            worker: Some(crate::model::Worker::simulated()),
            ..Default::default()
        };
        let settings = Settings {
            polyphonic: true,
            threshold: 0.001,
            ..Default::default()
        };
        e.process(&[0.], settings, |_, _| true);
        let mut events = Vec::new();
        let mut send = |_, event| {
            events.push(event);
            true
        };
        for peak in [0.0008, 0.001] {
            e.worker.as_ref().unwrap().inject_attack(peak);
            e.process(&[0.], settings, &mut send);
        }
        e.worker.as_mut().unwrap().stop_for_test();
        for _ in 0..3 {
            e.process(&[0.], settings, &mut send);
        }
        assert!(!e.neural);
        assert_eq!(e.overruns, 0);
        assert!(
            matches!(events.as_slice(), [Event::On { note: 60, velocity: 0.05, id: a }, Event::Off {note: 60, id: b}] if a == b)
        );
    }

    #[test]
    fn retries_only_unaccepted_releases_after_a_six_note_reset() {
        let mut e = Engine {
            wanted: std::array::from_fn(|i| {
                Some(Voice {
                    id: i as i32,
                    note: 40 + i as u8,
                    velocity: 0.5,
                })
            }),
            ..Default::default()
        };
        assert!(e.deliver(0, &mut |_, _| true));
        e.reset();
        let mut released = Vec::new();
        for limit in [2, 6] {
            e.process(&[0.; 64], Settings::default(), |offset, event| {
                assert_eq!(offset, 0);
                let Event::Off { id, note } = event else {
                    panic!()
                };
                if released.len() == limit {
                    return false;
                }
                released.push((id, note));
                true
            });
            assert_eq!(released.len(), limit);
        }
        assert_eq!(
            released,
            [(0, 40), (1, 41), (2, 42), (3, 43), (4, 44), (5, 45)]
        );
    }
}
