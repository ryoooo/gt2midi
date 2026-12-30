use Event::{Off, On};
use gt2midi::dsp::{Engine, Event, SAMPLE_RATE, Settings};

fn tone(note: u8, amp: f32) -> Vec<f32> {
    let hz = 440. * 2f32.powf((note as f32 - 69.) / 12.);
    (0..4800)
        .map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / SAMPLE_RATE as f32).sin())
        .collect()
}

fn run(samples: &[f32], block: usize) -> Vec<(usize, Event)> {
    let mut engine = Engine::default();
    let mut events = vec![];
    for (index, chunk) in samples.chunks(block).enumerate() {
        engine.process(chunk, Settings::default(), |offset, event| {
            assert!((offset as usize) < chunk.len());
            events.push((index * block + offset as usize, event));
            true
        });
    }
    events
}

#[test]
fn small_pitch_fluctuations_at_a_semitone_boundary_do_not_retrigger() {
    for direction in [-1., 1.] {
        let mut phase = 0f64;
        let input: Vec<_> = (0..SAMPLE_RATE / 2)
            .map(|i| {
                let time = i as f64 / SAMPLE_RATE as f64;
                let bend = if time < 0.1 {
                    0.
                } else if time < 0.4 {
                    0.5 + 0.04 * (std::f64::consts::TAU * 6. * time).sin()
                } else {
                    1.
                };
                let hz = 440. * 2f64.powf(direction * bend / 12.);
                phase += std::f64::consts::TAU * hz / SAMPLE_RATE as f64;
                0.2 * phase.sin() as f32
            })
            .collect();
        let events = run(&input, 128);
        assert!(
            matches!(events.as_slice(), [(_, On { note: 69, .. }), (off, Off { note: 69, .. }), (on, On { note, .. })]
                if (19200..20160).contains(off) && off == on && *note == (69. + direction) as u8),
            "{events:?}"
        );
    }
}

#[test]
fn open_strings_and_top_fret() {
    for n in [40, 45, 50, 55, 59, 64, 88] {
        let mut input = tone(n, 0.2);
        input.extend([0.; 2400]);
        let events = run(&input, 64);
        assert!(
            matches!(events.as_slice(),[(start,On{note,id,velocity}),(end,Off{note:k,id:j})]
            if *note==n && note==k && id==j && *start<1200 && *end>=4800 && *velocity>0. && *velocity<=1.),
            "{events:?}"
        );
    }
}

#[test]
fn below_gate_and_invalid_samples() {
    let mut input = tone(40, 0.005);
    input.extend([f32::NAN, f32::INFINITY]);
    assert!(run(&input, 128).is_empty());
}

#[test]
fn repick_is_off_then_on_at_same_sample_across_buffers() {
    let mut input = tone(64, 0.2);
    input.extend(tone(64, 0.8).into_iter().skip(36));
    input.extend([0.; 2000]);
    let events = run(&input, 64);
    for block in [1, 47, 128, 511, input.len()] {
        assert_eq!(run(&input, block), events)
    }
    assert!(matches!(events.as_slice(),[
        (_,On{id:0,note:64,..}),(i,Off{id:0,note:64}),
        (j,On{id:1,note:64,..}),(_,Off{id:1,note:64})] if i==j));
}

#[test]
fn loses_periodicity() {
    let mut input = tone(69, 0.2);
    input.extend([0.1; 5000]);
    assert!(matches!(
        run(&input, 128).as_slice(),
        [(_, On { note: 69, .. }), (_, Off { note: 69, .. })]
    ));
}

fn probe() -> Settings {
    Settings {
        probe: true,
        ..Settings::default()
    }
}

#[test]
fn failed_off_after_reset_blocks_new_on_until_next_buffer() {
    let mut engine = Engine::default();
    engine.process(&[0.1; 128], probe(), |i, e| {
        assert_eq!(i, 95);
        assert!(matches!(e, On { id: 0, .. }));
        true
    });
    engine.reset();
    engine.process(&[], probe(), |_, _| panic!());
    let mut rejected = vec![];
    engine.process(&[0.1; 128], probe(), |i, e| {
        rejected.push((i, e));
        false
    });
    assert_eq!(rejected, [(0, Off { id: 0, note: 69 })]);
    let mut retry = vec![];
    engine.process(&[0.1; 64], probe(), |i, e| {
        retry.push((i, e));
        true
    });
    assert!(matches!(
        retry.as_slice(),
        [(0, Off { id: 0, .. }), (0, On { id: 1, .. })]
    ));
}

#[test]
fn rejected_on_does_not_create_phantom_off() {
    let mut engine = Engine::default();
    engine.process(&[0.2; 128], probe(), |_, _| false);
    engine.reset();
    engine.process(&[0.; 2048], probe(), |_, _| panic!());
}

#[test]
fn leaving_probe_releases_note_and_restarts_detection() {
    let mut engine = Engine::default();
    engine.process(&[0.1; 128], probe(), |_, _| true);
    let mut events = vec![];
    engine.process(&tone(40, 0.2), Settings::default(), |i, e| {
        events.push((i, e));
        true
    });
    assert!(matches!(
        events.as_slice(),
        [(0, Off { note: 69, .. }), (_, On { note: 40, .. })]
    ));
}

#[test]
fn repeated_impulses_cannot_postpone_note_off() {
    let mut input = tone(69, 0.2);
    let end = input.len();
    input.extend((0..SAMPLE_RATE).map(|i| if i % (55 * 48) == 0 { 0.82 } else { 0.02 }));
    for block in [64, 128] {
        let events = run(&input, block);
        assert!(
            matches!(events.as_slice(),
            [(_, On { note: 69, .. }), (off, Off { note: 69, .. })]
            if (end..end + 70 * 48).contains(off)),
            "{events:?}"
        );
    }
}

#[test]
fn pitch_loss_requires_a_new_above_gate_attack() {
    let mut input = tone(69, 0.2);
    input.extend([0.1; 4800]);
    input.extend(tone(64, 0.005));
    let next = input.len();
    input.extend(tone(64, 0.2));
    for block in [64, 128] {
        let events = run(&input, block);
        assert!(
            matches!(events.as_slice(),
            [(_, On { note: 69, .. }), (_, Off { note: 69, .. }), (on, On { note: 64, .. })]
            if *on >= next),
            "{events:?}"
        );
    }
}

#[test]
fn recovering_pitch_resets_the_timeout() {
    let mut input = tone(69, 0.2);
    for _ in 0..2 {
        input.extend([0.1; 35 * 48]);
        input.extend(tone(69, 0.2));
    }
    input.extend([0.; 2400]);
    let events = run(&input, 64);
    assert!(
        matches!(events.as_slice(),
        [(_, On { note: 69, .. }), (off, Off { note: 69, .. })]
        if *off >= input.len() - 2400),
        "{events:?}"
    );
}

#[test]
fn soft_picking_triggers_and_velocity_keeps_dynamics() {
    let mut last = 0.;
    for amp in [0.008, 0.05, 0.2, 0.4, 0.9] {
        let events = run(&tone(69, amp), 64);
        let [
            (
                _,
                On {
                    note: 69, velocity, ..
                },
            ),
        ] = events.as_slice()
        else {
            panic!("amp={amp}: {events:?}");
        };
        assert!(*velocity > last && *velocity <= 1.);
        if amp < 0.5 {
            assert!(*velocity > (2. * amp).sqrt());
        }
        println!("amp={amp} velocity={}", (127. * velocity).round());
        last = *velocity;
    }
    assert_eq!(last, 1.);
}

#[test]
fn abrupt_fret_release_stops_before_next_pick() {
    for note in [40, 64] {
        for tail in [0., 0.005, 0.012] {
            let mut input = tone(note, 0.2);
            let release = input.len();
            // Residual vibration below the gate, or aperiodic contact noise.
            let mut seed = 42u32;
            for sample in tone(note, tail) {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                input.push(if tail > 0.01 {
                    tail * (seed as f32 / u32::MAX as f32 * 2. - 1.)
                } else {
                    sample
                });
            }
            input.extend([0.; 4800]);
            for block in [64, 128] {
                let events = run(&input, block);
                println!("note={note} tail={tail} {events:?}");
                assert!(matches!(events.as_slice(),[(_,On{..}),(off,Off{..})]
                    if (release..=release+16*48).contains(off)));
            }
        }
    }
}

#[test]
fn pitch_drift_at_the_end_of_a_fade_keeps_the_original_note() {
    for drift in [-2., -1., 1., 2.] {
        let mut phase = 0f64;
        let mut input: Vec<_> = (0..SAMPLE_RATE)
            .map(|i| {
                let t = i as f64 / SAMPLE_RATE as f64;
                let bend = drift * ((t - 0.65) / 0.09).clamp(0., 1.);
                phase += std::f64::consts::TAU * 440. * 2f64.powf(bend / 12.) / SAMPLE_RATE as f64;
                (0.2 * (-4. * t).exp() * phase.sin()) as f32
            })
            .collect();
        input.extend([0.; 2400]);
        let events = run(&input, 128);
        assert!(
            matches!(events.as_slice(), [(_, On { note: 69, .. }), (end, Off { note: 69, .. })]
                if *end >= SAMPLE_RATE * 4 / 5),
            "{drift}: {events:?}"
        );
    }
}

#[test]
fn late_semitone_change_still_tracks_at_playing_level_or_after_a_new_attack() {
    for decay in [0., 8.] {
        let mut input: Vec<_> = (0..SAMPLE_RATE / 2)
            .map(|i| {
                let t = i as f64 / SAMPLE_RATE as f64;
                (0.2 * (-decay * t).exp() * (std::f64::consts::TAU * 440. * t).sin()) as f32
            })
            .collect();
        input.extend(tone(70, if decay == 0. { 0.2 } else { 0.016 }));
        let events = run(&input, 64);
        assert!(
            matches!(events.as_slice(), [(_, On { note: 69, .. }), (off, Off { note: 69, .. }), (on, On { note: 70, .. })]
                if off == on && (24000..24960).contains(on)),
            "{decay}: {events:?}"
        );
    }
}

#[test]
fn fading_fundamental_does_not_retrigger_on_a_quiet_harmonic() {
    let mut input: Vec<_> = (0..4 * SAMPLE_RATE)
        .map(|i| {
            let t = i as f64 / SAMPLE_RATE as f64;
            let phase = std::f64::consts::TAU * 110. * t;
            let fundamental = 0.2 * (-1.6 * t).exp() * phase.sin();
            let harmonic = 0.01 * (-0.2 * t).exp() * (2. * phase).sin();
            (fundamental + harmonic) as f32
        })
        .collect();
    input.extend([0.; 2400]);
    let events = run(&input, 64);
    assert!(
        matches!(events.as_slice(), [(_, On { note: 45, .. }), (end, Off { note: 45, .. })]
            if *end >= 3 * SAMPLE_RATE),
        "{events:?}"
    );
}

#[test]
fn below_gate_harmonic_cannot_hold_a_lost_pitch_or_mask_a_soft_pick() {
    let mut input = tone(45, 0.02);
    input.extend(tone(57, 0.005));
    input.extend(tone(46, 0.008));
    for block in [64, 511] {
        let events = run(&input, block);
        assert!(
            matches!(events.as_slice(), [(_, On { note: 45, .. }), (off, Off { note: 45, .. }), (on, On { note: 46, .. })]
                if *off < 9600 && (9600..10800).contains(on)),
            "{events:?}"
        );
    }
}

#[test]
fn gradual_low_e_decay_does_not_trigger_fast_release() {
    let input: Vec<_> = (0..48000)
        .map(|i| {
            let t = i as f32 / 48000.;
            0.2 * (-3.8 * t).exp() * (std::f32::consts::TAU * 82.41 * t).sin()
        })
        .collect();
    let events = run(&input, 64);
    assert!(
        matches!(events.as_slice(), [(_, On { note: 40, .. })]),
        "{events:?}"
    );
}

#[test]
fn muted_gap_releases_before_same_note_returns() {
    let mut input = tone(64, 0.2);
    input.extend([0.; 1200]);
    input.extend(tone(64, 0.2));
    input.extend([0.; 2000]);
    for block in [64, 128] {
        let events = run(&input, block);
        assert!(
            matches!(events.as_slice(), [
            (_,On{id:0,note:64,..}),(i,Off{id:0,note:64}),
            (j,On{id:1,note:64,..}),(_,Off{id:1,note:64})] if *i<6000 && *j>=6000),
            "{events:?}"
        );
    }
}

#[test]
fn poly_without_a_model_releases_mono_and_stays_silent() {
    let mut e = Engine::default();
    let x = tone(64, 0.2);
    let mut events = Vec::new();
    let mut send = |_, ev| {
        events.push(ev);
        true
    };
    e.process(&x, Settings::default(), &mut send);
    let poly = Settings {
        polyphonic: true,
        ..Default::default()
    };
    e.process(&x, poly, &mut send);
    e.process(&x, poly, &mut send);
    e.process(&x, Settings::default(), &mut send);
    assert!(
        matches!(events.as_slice(),[On{id:a,note:64,..},Off{id:b,note:64},On{note:64,..}] if a==b)
    );
}

#[cfg(feature = "polyphonic")]
#[test]
#[ignore = "requires local model, ORT_DYLIB_PATH, and Guitar-TECHS DI"]
fn neural_worker_plays_and_releases_chord() {
    check_chord(128);
    check_chord(2048);
}

#[cfg(feature = "polyphonic")]
fn check_chord(block_size: usize) {
    let mut engine = Engine::default();
    engine
        .attach_model(std::path::Path::new("target/gdi2m-0.1.0/gdi2m_torch.pt"))
        .unwrap();
    let mut data = hound::WavReader::open("target/di/7.wav")
        .unwrap()
        .samples::<f32>()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    data.resize(data.len() + 24000, 0.);
    let mut held = std::collections::BTreeMap::new();
    let mut notes = Vec::new();
    let s = Settings {
        polyphonic: true,
        ..Default::default()
    };
    for block in data.chunks(block_size) {
        engine.process(block, s, |_, ev| {
            match ev {
                On { id, note, .. } => {
                    notes.push(note);
                    assert!(held.insert(id, note).is_none());
                }
                Off { id, note } => assert_eq!(held.remove(&id), Some(note)),
            }
            true
        });
        // Give the worker headroom even on a busy development machine.
        std::thread::sleep(std::time::Duration::from_millis(
            (block_size / 128 * 5) as u64,
        ));
    }
    assert!(held.is_empty());
    assert_eq!(notes, [51, 58, 61, 67]);
}
