use gt2midi::dsp::{Engine, Event, SAMPLE_RATE, Settings};
use std::time::Instant;

const TRIALS: usize = 100;
const TONE: usize = SAMPLE_RATE / 10;
const TRIAL: usize = TONE + SAMPLE_RATE / 20;

fn run(data: &[f32], block: usize) -> Vec<(usize, Event)> {
    let mut engine = Engine::default();
    let mut events = Vec::with_capacity(data.len() / TRIAL * 2);
    let mut worst = 0;
    let start = Instant::now();
    for (k, chunk) in data.chunks(block).enumerate() {
        let t = Instant::now();
        engine.process(chunk, Settings::default(), |offset, event| {
            events.push((k * block + offset as usize, event));
            true
        });
        worst = worst.max(t.elapsed().as_nanos());
    }
    print!(
        "block={block} time={:.2}% worst={:.1}us ",
        start.elapsed().as_secs_f64() * (SAMPLE_RATE * 100) as f64 / data.len() as f64,
        worst as f64 / 1000.
    );
    events
}

fn read_wav(path: String) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
    let mut r = hound::WavReader::open(path)?;
    let s = r.spec();
    if s.channels != 1 || s.sample_rate != SAMPLE_RATE as u32 {
        return Err("expected mono 48 kHz WAV".into());
    }
    let mut data = match s.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<Vec<_>, _>>()?,
        _ => {
            let scale = 2f32.powi(s.bits_per_sample as i32 - 1);
            r.samples::<i32>()
                .map(|v| v.map(|n| n as f32 / scale))
                .collect::<Result<Vec<_>, _>>()?
        }
    };
    data.extend([0.; SAMPLE_RATE / 25]);
    Ok(data)
}

fn synthetic(note: u8, amp: f32, harm: f32) -> Vec<f32> {
    let mut data = Vec::with_capacity(TRIALS * TRIAL);
    let ratio = 2f32.powf((note as f32 - 69.) / 12.);
    for k in 0..TRIALS {
        for j in 0..TONE {
            let p = std::f32::consts::TAU
                * (j as f32 * 440. * ratio / SAMPLE_RATE as f32 + k as f32 / TRIALS as f32);
            data.push(amp * (p.sin() + harm * (2. * p).sin()));
        }
        data.extend([0.; TRIAL - TONE]);
    }

    data
}

fn report(events: &[(usize, Event)], note: u8) {
    let mut delays = Vec::new();
    let (mut wrong, mut miss, mut extra, mut stuck) = (0, 0, 0, 0);
    let mut events = events.iter().copied().peekable();
    let mut held = false;
    for trial in 0..TRIALS {
        let mut seen = false;
        while let Some((i, event)) = events.next_if(|(i, _)| *i < (trial + 1) * TRIAL) {
            if let Event::On { note: n, .. } = event {
                held = true;
                if seen {
                    extra += 1
                } else if n != note {
                    wrong += 1
                } else {
                    delays.push((i % TRIAL) as f32 * 1000. / SAMPLE_RATE as f32)
                }
                seen = true;
            } else {
                held = false;
            }
        }
        if !seen {
            miss += 1
        }
        if held {
            stuck += 1
        }
    }
    delays.sort_by(f32::total_cmp);
    let percentile = |p: usize| {
        if delays.is_empty() {
            f32::NAN
        } else {
            delays[(delays.len() * p).div_ceil(100) - 1]
        }
    };
    println!(
        "{:.2}/{:.2}/{:.2}ms wrong={wrong} miss={miss} extra={extra} stuck={stuck}",
        percentile(50),
        percentile(95),
        percentile(100)
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(path) = std::env::args().nth(1) {
        let data = read_wav(path)?;
        for block in [64, 128] {
            let e = run(&data, block);
            println!("sample,event");
            for (i, event) in e {
                println!("{i},{event:?}");
            }
        }
        return Ok(());
    }
    for (note, amp, harm) in [
        (40, 0.2, 0.),
        (64, 0.2, 0.),
        (76, 0.2, 0.),
        (40, 0.015, 0.),
        (40, 0.1, 2.),
    ] {
        let data = synthetic(note, amp, harm);
        for block in [64, 128] {
            let events = run(&data, block);
            print!("n={note} a={amp} h={harm} ");
            report(&events, note);
        }
    }
    Ok(())
}
