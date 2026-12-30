mod common;
use gt2midi::model::Model;
use std::time::Instant;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cases: &[(&str, &[u8])] = &[
        ("Em", &[40, 47, 52, 55, 59, 64]),
        ("C", &[48, 52, 55, 60, 64]),
        ("F", &[41, 48, 53, 57, 60, 65]),
        ("E5", &[40, 47]),
        ("G7", &[43, 47, 50, 55, 59, 65]),
        ("Cmaj7", &[48, 52, 55, 59, 64]),
        ("Am7", &[45, 52, 55, 60, 64]),
        ("AmMaj7", &[45, 52, 56, 60, 64]),
        ("Bdim", &[47, 53, 59, 62]),
        ("Cdim7", &[48, 54, 57, 63]),
        ("Bm7b5", &[47, 53, 57, 62]),
        ("Caug", &[48, 52, 56, 60, 64]),
        ("Asus2", &[45, 52, 57, 59, 64]),
        ("Cadd9", &[48, 52, 55, 62, 64]),
        ("C6/9", &[48, 52, 57, 62, 67]),
        ("Cmaj9", &[48, 52, 59, 62, 67]),
        ("Dm11", &[50, 55, 60, 65]),
        ("G13", &[43, 53, 59, 64]),
        ("E7#9", &[52, 56, 62, 67]),
        ("G7b9", &[43, 53, 59, 62, 68]),
        ("G7b5", &[43, 53, 59, 61]),
        ("G7b13", &[43, 53, 59, 63]),
        ("Cmaj7#11", &[48, 54, 59, 64]),
        ("C/E", &[40, 48, 52, 55, 60, 64]),
        ("cluster", &[55, 56, 57]),
    ];
    let block = 256;
    for &(name, notes) in cases {
        let mut first = vec![];
        let mut delays = vec![];
        let mut total = 0;
        let mut worst = 0;
        let mut exact = 0;
        for trial in 0..16 {
            let mut data = vec![0.; 12000];
            let mut model =
                Model::load(std::path::Path::new("target/gdi2m-0.1.0/gdi2m_torch.pt"), 4)?;
            for _ in 0..80 {
                model.step(&[0.; 128], |_, _| {})?;
            }
            let gap = [0, 96, 240, 480][trial % 4];
            for (k, &note) in notes.iter().enumerate() {
                let step =
                    std::f32::consts::TAU * 440. * 2f32.powf((note as f32 - 69.) / 12.) / 48000.;
                for (i, x) in data[k * gap..8400].iter_mut().enumerate() {
                    let a = i as f32 * step + (trial + k) as f32;
                    *x += 0.08 * (a.sin() + 0.32 * (2. * a).sin() + 0.15 * (3. * a).sin());
                }
            }
            let mut start = None;
            let mut seen = [false; 128];
            let mut held = [false; 128];
            let mut correct = false;
            for b in 0..data.len().div_ceil(block) + 64 {
                let now = Instant::now();
                let t = (b + 1) * block;
                model.step(&common::hop(&data, b), |note, on| {
                    if on {
                        start.get_or_insert(t);
                        total += 1;
                        held[note as usize] = true;
                        if let Some(k) = notes.iter().position(|&n| n == note) {
                            let dt = t as i32 - (k * gap) as i32;
                            if !seen[note as usize] && (0..=2400).contains(&dt) {
                                seen[note as usize] = true;
                                delays.push(dt);
                            }
                        }
                    } else {
                        held[note as usize] = false;
                    }
                })?;
                worst = worst.max(now.elapsed().as_micros());
                if t <= 6000 {
                    correct = held.iter().filter(|&&h| h).count() == notes.len()
                        && notes.iter().all(|&n| held[n as usize]);
                }
            }

            first.extend(start);
            exact += usize::from(correct);
        }
        first.sort();
        delays.sort();
        let p = delays.len();
        println!(
            "block={block} {name:10} first_p95={:.2}ms f1_10={:.3} f1_20={:.3} f1_50={:.3} exact={exact}/16 matched_p95={:.2}ms worst={worst}us",
            first.last().map_or(f32::NAN, |d| *d as f32 / 48.),
            2. * delays.partition_point(|d| *d <= 480) as f32 / (total + 16 * notes.len()) as f32,
            2. * delays.partition_point(|d| *d <= 960) as f32 / (total + 16 * notes.len()) as f32,
            2. * p as f32 / (total + 16 * notes.len()) as f32,
            delays
                .get((95 * p).div_ceil(100).saturating_sub(1))
                .map_or(f32::NAN, |d| *d as f32 / 48.)
        );
    }
    Ok(())
}
