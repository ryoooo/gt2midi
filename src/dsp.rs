//! Mono, 48 kHz. Times are measured at the newest observed input sample.
pub(crate) const DEFAULT_GATE_DB: f32 = -44.;

#[derive(Clone, Copy)]
pub struct Settings {
    pub threshold: f32,
    pub min: u8,
    pub max: u8,
    pub a4: f32,
    pub confirmations: u8,
    pub probe: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            threshold: 10f32.powf(DEFAULT_GATE_DB / 20.),
            min: 40,
            max: 88,
            a4: 440.,
            confirmations: 2,
            probe: false,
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
    On { id: i32, note: u8, velocity: f32 },
    Off { id: i32, note: u8 },
}

#[derive(Clone, Copy)]
struct Voice {
    id: i32,
    note: u8,
    velocity: f32,
}

#[derive(Default)]
struct Tracker {
    pitch: Pitch,
    age: usize,
    quiet: usize,
    dropped: usize,
    peak: f32,
    candidate: Option<u8>,
    matches: u8,
    since_pitch: usize,
    below_gate: usize,
    repick: bool,
}

enum Change {
    Start(u8, f32),
    Stop,
}

impl Tracker {
    fn restart(&mut self, repick: bool) {
        self.pitch.clear();
        self.age = 0;
        self.dropped = 0;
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
        if self.age == 0 && level < s.threshold {
            return None;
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
            if level < self.peak * 0.18 {
                self.dropped += 1;
                if self.dropped >= FAST_RELEASE
                    && (self.below_gate >= FAST_RELEASE || self.since_pitch >= FAST_RELEASE)
                {
                    self.restart(false);
                    return Some(Change::Stop);
                }
            } else {
                self.dropped = 0;
            }
        }
        self.peak = level.max(self.peak * 0.999);
        self.age += 1;
        if !s.probe {
            self.pitch.push(x, self.age);
        }
        if !self.age.is_multiple_of(MS) && self.since_pitch < PITCH_TIMEOUT {
            return None;
        }
        // A loud aperiodic signal may already have opened the gate before the note.
        let result = if self.quiet >= MS || (active.is_none() && self.below_gate >= WINDOW_SAMPLES)
        {
            None
        } else if s.probe {
            Some(69)
        } else {
            self.pitch.estimate(s)
        };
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
        self.matches = self.matches.saturating_add(1);
        if self.matches < s.confirmations || (active == Some(note) && !self.repick) {
            return None;
        }
        self.repick = false;
        // Lift soft and medium strikes without lowering the saturation point.
        let v = (self.peak * 2.).sqrt().clamp(0.05, 1.);
        let velocity = v + 0.5 * v * (1. - v);
        Some(Change::Start(note, velocity))
    }
}

#[derive(Default)]
pub struct Engine {
    tracker: Tracker,
    next_id: i32,
    wanted: Option<Voice>,
    sent: Option<Voice>,
    probe: bool,
}

impl Engine {
    /// Preserve the last accepted note so the next nonempty block can release it.
    pub fn reset(&mut self) {
        self.tracker.restart(false);
        self.wanted = None;
    }

    /// Offsets are relative to this block. A rejected event stops delivery for
    /// this block only. Analysis continues, retaining the latest desired voice.
    pub fn process(
        &mut self,
        input: &[f32],
        s: Settings,
        mut send: impl FnMut(u32, Event) -> bool,
    ) {
        if self.probe != s.probe
            || (!s.probe
                && self
                    .wanted
                    .is_some_and(|v| !(s.min..=s.max).contains(&v.note)))
        {
            self.reset();
        }
        self.probe = s.probe;
        let mut blocked = false;
        for (i, &x) in input.iter().enumerate() {
            let x = if x.is_finite() { x } else { 0. };
            let change = self.tracker.step(x, s, self.wanted.map(|v| v.note));
            match change {
                Some(Change::Start(note, velocity)) => {
                    let id = self.next_id;
                    self.next_id = id.checked_add(1).unwrap_or(0);
                    self.wanted = Some(Voice { id, note, velocity });
                }
                Some(Change::Stop) => self.wanted = None,
                None if i != 0 => continue,
                None => {} // Retry outstanding events at the start of a block.
            }
            if !blocked {
                blocked = !self.deliver(i as u32, &mut send);
            }
        }
    }

    fn deliver(&mut self, offset: u32, send: &mut impl FnMut(u32, Event) -> bool) -> bool {
        if self.sent.map(|v| v.id) == self.wanted.map(|v| v.id) {
            return true;
        }
        if let Some(Voice { id, note, .. }) = self.sent {
            if !send(offset, Event::Off { id, note }) {
                return false;
            }
            self.sent = None;
        }
        if let Some(Voice { id, note, velocity }) = self.wanted {
            if !send(offset, Event::On { id, note, velocity }) {
                return false;
            }
            self.sent = self.wanted;
        }
        true
    }
}
