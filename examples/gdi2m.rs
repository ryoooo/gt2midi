mod common;
use gt2midi::model::Model;
use std::{path::Path, time::Instant};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new("target/gdi2m-0.1.0/gdi2m_torch.pt");
    for path in std::env::args().skip(1) {
        let mut r = hound::WavReader::open(&path)?;
        let fmt = r.spec();
        if fmt.channels != 1 || fmt.sample_rate != 48000 {
            return Err("expected mono 48 kHz".into());
        }
        let samples = match fmt.sample_format {
            hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<Vec<_>, _>>()?,
            _ => r
                .samples::<i32>()
                .map(|s| s.map(|x| x as f32 / 2f32.powi(fmt.bits_per_sample as i32 - 1)))
                .collect::<Result<Vec<_>, _>>()?,
        };
        let mut model = Model::load(root, 4)?;
        for _ in 0..80 {
            model.step(&[0.; 128], |_, _| {})?;
        }
        let mut times = Vec::new();
        let mut events = Vec::new();
        for frame in 0..samples.len().div_ceil(256) + 64 {
            let now = Instant::now();
            let x = common::hop(&samples, frame);
            model.step(&x, |note, on| events.push((frame + 1, note, on)))?;
            times.push(now.elapsed().as_secs_f64() * 1000.);
        }
        times.sort_by(f64::total_cmp);
        println!(
            "{path} p50={:.3} p99={:.3} ms",
            times[times.len() / 2],
            times[(times.len() * 99).div_ceil(100) - 1]
        );
        for (f, n, on) in events {
            println!(
                "{:.3} {} {n}",
                f as f64 * 128. / 24.,
                if on { "on" } else { "off" }
            );
        }
    }
    Ok(())
}
