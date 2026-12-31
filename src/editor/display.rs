use super::*;

const FIRST: u8 = 36;
const LAST: u8 = 88;

fn black(n: u8) -> bool {
    matches!(n % 12, 1 | 3 | 6 | 8 | 10)
}

// Five columns per character, most significant row at the top.
fn glyph(c: char) -> [u8; 7] {
    match c {
        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [15, 16, 16, 16, 16, 16, 15],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [15, 16, 16, 23, 17, 17, 14],
        '#' => [10, 10, 31, 10, 31, 10, 10],
        _ => [0, 0, 0, 31, 0, 0, 0],
    }
}

impl View<'_> {
    fn dots(&self, x: f32, y: f32, s: &str, pitch: f32) {
        for (i, c) in s.chars().enumerate() {
            for (row, bits) in glyph(c).into_iter().enumerate() {
                for col in 0..5 {
                    if bits & (16 >> col) != 0 {
                        let divisions = if pitch >= 8. { 2 } else { 1 };
                        let step = pitch / divisions as f32;
                        for dy in 0..divisions {
                            for dx in 0..divisions {
                                let rect = self.rect(
                                    x + dx as f32 * step + (i * 6 + col) as f32 * pitch,
                                    y + dy as f32 * step + row as f32 * pitch,
                                    step - 1.,
                                    step - 1.,
                                );
                                self.ui.painter().rect_filled(rect, 0., TEXT);
                            }
                        }
                    }
                }
            }
        }
    }

    fn keyboard(&self, notes: u64) {
        let p = self.ui.painter();
        let width = 744. / (FIRST..=LAST).filter(|&n| !black(n)).count() as f32;
        // Draw the raised keys last so both kinds of key can light independently.
        for raised in [false, true] {
            let mut x = 48.;
            for n in FIRST..=LAST {
                if black(n) == raised {
                    let (rect, color) = if raised {
                        (self.rect(x - width * 0.3, 178., width * 0.6, 21.), PANEL)
                    } else {
                        (self.rect(x, 178., width - 1., 33.), TEXT)
                    };
                    let active = notes & (1 << (n - FIRST)) != 0;
                    p.rect_filled(rect, 1., if active { MINT } else { color });
                }
                if !black(n) {
                    x += width;
                }
            }
        }
    }

    fn bar(&self, y: f32, label: &str, value: &str, amount: f32) {
        self.label(48., y, label, 13., TEXT);
        self.value(525., y, value, TEXT);
        for i in 0..72 {
            let lit = (i as f32 + 0.5) <= amount * 72.;
            self.ui.painter().rect_filled(
                self.rect(138. + 4. * i as f32, y - 5., 3., 10.),
                0.,
                if lit { TEXT } else { TRACK },
            );
        }
    }

    pub(super) fn display(&self, level: f32, voice: u32, notes: u64, gate: f32) {
        let p = self.ui.painter();
        for (inset, color) in [(0., MUTED), (1., PANEL), (5., TRACK), (6., Color32::BLACK)] {
            p.rect_filled(self.rect(24., 56., 792., 171.).shrink(inset), 12., color);
        }
        finish::glass(self.ui, self.rect(30., 62., 780., 159.));
        let db = level.log10() * 20.;
        let input = if db < -72. {
            "– dB".into()
        } else {
            format!("{db:.1} dB")
        };
        self.bar(103., "INPUT", &input, (db + 72.) / 72.);
        let velocity = voice & 255;
        self.bar(
            151.,
            "VELOCITY",
            &velocity.to_string(),
            velocity as f32 / 127.,
        );
        for db in (-72..=0).step_by(12) {
            let x = 426. + 4. * db as f32;
            self.center(x, 78., &db.to_string(), 11., MUTED);
            p.rect_filled(self.rect(x, 87., 1., 6.), 0., MUTED);
        }
        let x = 426. + 4. * gate;
        for i in 0..5 {
            let d = i as f32;
            p.rect_filled(self.rect(x - d, 111. + d, 2. * d + 1., 1.), 0., MINT);
        }
        self.center(x, 126., &format!("GATE {gate:.1}"), 12., MINT);
        p.rect_filled(self.rect(542., 74., 1., 89.), 0., TRACK);
        self.center(676., 81., "M I D I   O U T", 12., TEXT);
        if notes.count_ones() > 1 {
            for (i, n) in (FIRST..=LAST)
                .filter(|n| notes & (1 << (n - FIRST)) != 0)
                .take(6)
                .enumerate()
            {
                self.dots(
                    564. + i as f32 % 3. * 79.,
                    97. + (i / 3) as f32 * 34.,
                    &note_name(n),
                    4.,
                );
            }
        } else if notes != 0 {
            let n = FIRST + notes.trailing_zeros() as u8;
            let name = note_name(n);
            self.dots(561., 99., &name, if black(n) { 8. } else { 10. });
            self.dots(706., 122., &format!("{n:03}"), 5.);
        } else {
            self.dots(637., 105., "--", 7.);
        }
        self.keyboard(notes);
    }
}
