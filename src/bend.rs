//! Monophonic articulation. One observation per millisecond.
pub const CENTER: u16 = 8192;

#[derive(Default)]
pub struct Bend {
    history: [f32; 10],
    cursor: usize,
    jump: u8,
    target: Option<u8>,
    stable: u8,
    filtered: f32,
    turning: TurningPoints,
    last_ms: usize,
    pub value: Option<u16>,
}

// Repeated changes of direction distinguish vibrato from a one-way
// pitch drift as the string dies away. Ignore sub-two-cent jitter.
#[derive(Default)]
struct TurningPoints {
    extreme: f32,
    smoothed: f32,
    rising: bool,
    last_turn: Option<usize>,
    intervals: u8,
}

impl Bend {
    pub fn vibrato(&mut self, delta: f32, ms: usize) -> bool {
        let v = &mut self.turning;
        v.smoothed += 0.18 * (delta - v.smoothed);
        let delta = v.smoothed;
        let retreat = if v.rising {
            v.extreme - delta
        } else {
            delta - v.extreme
        };
        if retreat < 0. {
            v.extreme = delta;
        } else if retreat >= 0.02 {
            v.intervals = if v
                .last_turn
                .is_some_and(|t| (35..=180).contains(&ms.saturating_sub(t)))
            {
                v.intervals.saturating_add(1)
            } else {
                0
            };
            v.last_turn = Some(ms);
            v.extreme = delta;
            v.rising = !v.rising;
        }
        v.intervals >= 2 && v.last_turn.is_some_and(|t| ms.saturating_sub(t) <= 180)
    }

    pub fn start(&mut self, pitch: f32, key: u8, range: u8, ms: usize) {
        *self = Self {
            history: [pitch; 10],
            filtered: pitch - key as f32,
            last_ms: ms,
            ..Self::default()
        };
        self.value = Some(encode(self.filtered, range));
    }

    // A rapid transition can end before its destination has settled.
    pub fn retrigger(&mut self, pitch: f32, key: u8, range: u8, a: f32) -> bool {
        let delta = (pitch - key as f32).abs();
        if (pitch - self.history[self.cursor]).abs() >= 2. - 1.6 * a {
            self.jump = 24;
        } else {
            self.jump = self.jump.saturating_sub(1);
        }
        self.history[self.cursor] = pitch;
        self.cursor = (self.cursor + 1) % 10;
        let note = pitch.round() as u8;
        let outside = delta > range as f32 + 0.05;
        if !outside && (delta < 2.5 - 1.8 * a || self.jump == 0) {
            self.target = None;
            return false;
        }
        if self.target != Some(note) {
            self.target = Some(note);
            self.stable = 0;
        }
        self.stable = self.stable.saturating_add(1);
        self.stable >= (16. - 12. * a).round() as u8
    }

    pub fn update(&mut self, delta: f32, range: u8, ms: usize) -> bool {
        if self.target.is_some() {
            return false;
        }
        self.filtered += 0.18126925 * (delta - self.filtered);
        let next = encode(self.filtered, range);
        let old = self.value.unwrap_or(CENTER);
        if next == old
            || (next != CENTER
                && (ms.saturating_sub(self.last_ms) < 4
                    || old.abs_diff(next) as u32 * range as u32 * 200 < 8192))
        {
            return false;
        }
        self.value = Some(next);
        self.last_ms = ms;
        true
    }
}
fn encode(delta: f32, range: u8) -> u16 {
    let weight = ((delta.abs() - 0.01) / 0.01).clamp(0., 1.);
    let x = (delta * weight / range as f32).clamp(-1., 1.);
    (8192. + x * if x < 0. { 8192. } else { 8191. }).round() as u16
}
