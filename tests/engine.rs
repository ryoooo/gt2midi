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
                Event::PitchBend { .. } => panic!("unexpected mono bend"),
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

fn phrase(offset: impl Fn(f64) -> f64) -> Vec<f32> {
    let mut phase = 0.;
    (0..24000)
        .map(|i| {
            let t = i as f64 / 48000.;
            phase += std::f64::consts::TAU * 440. * 2f64.powf(offset(t) / 12.) / 48000.;
            if t < 0.45 {
                0.2 * phase.sin() as f32
            } else {
                0.
            }
        })
        .collect()
}

fn bent(input: &[f32], a: f32, block: usize) -> Vec<(usize, Event)> {
    let mut e = Engine::default();
    let mut log = vec![];
    for (i, x) in input.chunks(block).enumerate() {
        e.process(
            x,
            Settings {
                bend_range: 2,
                articulation: a,
                ..Settings::default()
            },
            |t, v| {
                log.push((i * block + t as usize, v));
                true
            },
        );
    }
    log
}

#[test]
fn bend_sweep_and_vibrato() {
    for sign in [-1., 1.] {
        for input in [
            phrase(|t| sign * ((t - 0.1) * 10.).clamp(0., 2.)),
            phrase(|t| 0.32 * (t * 6. * std::f64::consts::TAU).sin()),
        ] {
            let events = bent(&input, 1., 64);
            assert_eq!(events, bent(&input, 1., 128));
            assert_eq!(
                events
                    .iter()
                    .filter(|(_, v)| matches!(v, On { .. }))
                    .count(),
                1
            );
            assert!(
                events
                    .iter()
                    .any(|(_, v)| matches!(v,Event::PitchBend{value} if value.abs_diff(8192)>1000))
            );
            assert!(matches!(
                events.last(),
                Some((_, Event::PitchBend { value: 8192 }))
            ));
        }
    }
}
#[test]
fn articulation_controls_legato() {
    for direction in [-1., 1.] {
        let input = phrase(|t| if t < 0.1 { 0. } else { direction });
        let counts = [0., 0.25, 0.5, 0.75, 1.].map(|a| {
            bent(&input, a, 64)
                .iter()
                .filter(|(_, v)| matches!(v, On { .. }))
                .count()
        });
        assert!(
            counts.is_sorted() && counts[0] == 1 && counts[4] == 2,
            "{counts:?}"
        );
    }
}

#[test]
fn reset_retries_rejected_center_before_new_note() {
    let mut e = Engine::default();
    e.process(
        &phrase(|_| 0.3)[..4800],
        Settings {
            bend_range: 2,
            ..Settings::default()
        },
        |_, _| true,
    );
    e.reset();
    let mut events = vec![];
    e.process(&[0.], Settings::default(), |_, v| {
        events.push(v);
        matches!(v, Off { .. })
    });
    e.process(&tone(69, 0.2), Settings::default(), |_, v| {
        events.push(v);
        true
    });
    assert!(
        matches!(
            events.as_slice(),
            [
                Off { .. },
                Event::PitchBend { value: 8192 },
                Event::PitchBend { value: 8192 },
                On { .. }
            ]
        ),
        "{events:?}"
    );
}

#[test]
fn bend_latency_and_range() {
    for block in [64, 128] {
        let input = phrase(|t| ((t - 0.1) * 10.).clamp(0., 2.));
        let events = bent(&input, 0.4, block);
        assert_eq!(events[0], run(&input, block)[0]);
        let mut delays = vec![];
        for cents in 10..190 {
            let (sample,_)=events.iter().find(|(_,v)|matches!(v,Event::PitchBend{value} if *value as i32>=8192+cents*8191/200)).unwrap();
            delays.push(*sample as f32 / 48. - 100. - cents as f32);
        }
        delays.sort_by(f32::total_cmp);
        println!("block={block} A4 ramp p95={} ms", delays[171]);
        assert!(delays[171] <= 20.);
        let beyond = bent(&phrase(|t| ((t - 0.1) * 12.).clamp(0., 3.)), 0., block);
        assert!(
            beyond
                .iter()
                .any(|(_, v)| matches!(v, On { note: 71 | 72, .. }))
        );
    }
}

#[test]
fn fret_release_with_pitched_residue_above_gate() {
    for block in [64, 128] {
        for amp in [0.008, 0.012, 0.02] {
            let mut x = phrase(|t| -((t - 0.3) * 100.).clamp(0., 1.));
            let release = 14400;
            for sample in &mut x[release..] {
                *sample *= amp / 0.2;
            }
            x.extend(tone(69, 0.009));
            for range in [2, 0] {
                let mut e = Engine::default();
                let mut notes = vec![];
                for (i, b) in x.chunks(block).enumerate() {
                    e.process(
                        b,
                        Settings {
                            bend_range: range,
                            ..Settings::default()
                        },
                        |t, v| {
                            if !matches!(v, Event::PitchBend { .. }) {
                                notes.push((i * block + t as usize, v));
                            }
                            true
                        },
                    );
                }
                assert!(
                    matches!(notes.as_slice(),[(_,On{note:69,..}),(off,Off{..}),(on,On{note:69,..})] if (release..=release+16*48).contains(off) && (24000..25000).contains(on)),
                    "{range} {amp} {notes:?}"
                );
            }
        }
    }
}

#[test]
fn muting_does_not_play_a_different_pitch() {
    for range in [0, 2] {
        for offset in [-1., -5., 12.] {
            for tail in [0.012, 0.04, 0.06] {
                let mut input = phrase(|t| offset * ((t - 0.12) / 0.005).clamp(0., 1.));
                for (i, x) in input.iter_mut().enumerate() {
                    let t = i as f32 / 48000. - 0.12;
                    *x *= 1. - (1. - tail / 0.2) * (t / 0.006).clamp(0., 1.);
                    if t > 0.09 {
                        *x = 0.;
                    }
                }
                let mut engine = Engine::default();
                input.extend(tone(67, 0.02));
                let mut events = vec![];
                for (i, block) in input.chunks(64).enumerate() {
                    engine.process(
                        block,
                        Settings {
                            bend_range: range,
                            ..Settings::default()
                        },
                        |t, e| {
                            match e {
                                Event::PitchBend { value } => assert!(
                                    value.abs_diff(8192) <= 2048,
                                    "{range} {offset} {tail} {value}"
                                ),
                                _ => events.push((i * 64 + t as usize, e)),
                            }
                            true
                        },
                    );
                }
                assert!(
                    matches!(events.as_slice(),[
                    (_,On{note:69,..}),(off,Off{note:69,..}),(on,On{note:67,..})
                ] if (5760..=6720).contains(off) && (24000..25000).contains(on)),
                    "{range} {offset} {tail} {events:?}"
                );
            }
        }
    }
}

#[test]
fn lifting_finger_leaves_no_extra_note() {
    for range in [0, 2] {
        for fade in [6., 20., 40., 80.] {
            for change in [2., 3., -1., -5.] {
                for key in [40, 45, 50, 55, 59, 64, 69] {
                    for phase in 0..8 {
                        let mut p = phase as f64 * std::f64::consts::FRAC_PI_4;
                        let mut engine = Engine::default();
                        let mut events = vec![];
                        let block = if phase % 2 == 0 { 64 } else { 128 };
                        let gain = if phase < 4 { 0.2 } else { 0.08 };
                        let mut samples = [0.; 128];
                        for start in (0..19200).step_by(block) {
                            for (i, x) in samples[..block].iter_mut().enumerate() {
                                let t = (start + i) as f64 / 48. - 120.;
                                let f = (t / fade).clamp(0., 1.);
                                let shift = if change < 0. {
                                    change * (t / 5.).clamp(0., 1.)
                                } else {
                                    0.
                                };
                                p += std::f64::consts::TAU
                                    * 440.
                                    * 2f64.powf((key as f64 + shift - 69.) / 12.)
                                    / 48000.;
                                let y = if change > 0. {
                                    (1. - f) * p.sin() + 0.2 * (change * p).sin()
                                } else {
                                    (1. - 0.8 * f) * p.sin()
                                };
                                *x = if t < fade + 90. {
                                    (gain * y) as f32
                                } else {
                                    0.
                                };
                            }
                            let settings = Settings {
                                bend_range: range,
                                ..Settings::default()
                            };
                            engine.process(&samples[..block], settings, |t, e| {
                                if !matches!(e,Event::PitchBend{value} if value.abs_diff(8192)<2048)
                                {
                                    events.push((start + t as usize, e));
                                }
                                true
                            });
                        }
                        assert!(
                            matches!(events.as_slice(),[(_,On{note,..}),(off,Off{..})] if *note==key && *off>=5760),
                            "{range} {fade} {change} {key} {phase} {events:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn fading_bend_and_intentional_octave_still_track() {
    let mut input = phrase(|t| ((t - 0.1) * 10.).clamp(0., 2.));
    for (i, x) in input.iter_mut().enumerate() {
        *x *= (-3. * i as f32 / 48000.).exp();
    }
    let events = bent(&input, 0.4, 64);
    assert!(
        events
            .iter()
            .any(|(_, e)| matches!(e,Event::PitchBend{value} if *value>16000))
    );
    let mut x = tone(52, 0.04);
    x.extend(tone(64, 0.2));
    for events in [run(&x, 128), bent(&x, 0.4, 128)] {
        assert!(
            events
                .iter()
                .any(|(t, e)| *t >= 4800 && matches!(e, On { note: 64, .. }))
        );
    }
}

#[test]
fn quiet_vibrato_tracks_each_cycle_until_mute() {
    for key in [40., 64., 69.] {
        for depth in [4., 32.] {
            for hz in [4, 6, 8] {
                let mut phase = 0.;
                let mut input: Vec<_> = (0..48000)
                    .map(|i| {
                        let t = i as f64 / 48000.;
                        let offset = depth * (std::f64::consts::TAU * hz as f64 * t).sin();
                        phase += std::f64::consts::TAU
                            * 440.
                            * 2f64.powf((key - 69. + offset / 100.) / 12.)
                            / 48000.;
                        (0.2 * (-2.5 * t).exp() * phase.sin()) as f32
                    })
                    .collect();
                input.extend([0.; 2400]);
                let events = bent(&input, 0.4, 64);
                assert_eq!(events, bent(&input, 0.4, 128));
                let mut notes = vec![];
                let mut cycles = vec![(0f32, 0f32); hz];
                for (t, e) in events {
                    if let Event::PitchBend { value } = e {
                        if t < 48000 {
                            let c = (value as f32 - 8192.) * 200. / 8192.;
                            let (lo, hi) = &mut cycles[t * hz / 48000];
                            *lo = lo.min(c);
                            *hi = hi.max(c);
                        }
                    } else {
                        notes.push((t, e));
                    }
                }
                assert!(
                    matches!(notes.as_slice(),[(_,On{..}),(off,Off{..})] if (48000..=48768).contains(off))
                );
                let min = depth as f32 * 0.75;
                assert!(
                    cycles.iter().all(|&(lo, hi)| lo <= -min && hi >= min),
                    "{key} {depth} {hz} {cycles:?}"
                );
            }
        }
    }
}

#[test]
fn upward_vibrato_does_not_follow_a_released_string() {
    let mut x = phrase(|t| 0.18 * (1. - (std::f64::consts::TAU * 6. * t).cos()));
    let release = 19200;
    x.truncate(release);
    x.extend(tone(81, 0.02));
    x.extend([0.; 2400]);
    let events = bent(&x, 0.4, 128);
    assert!(
        events
            .iter()
            .any(|(_, e)| matches!(e,Event::PitchBend{value} if *value>9400))
    );
    assert!(
        !events
            .iter()
            .any(|(t, e)| *t >= release && matches!(e, On { .. }))
    );
    assert!(
        events
            .iter()
            .any(|(t, e)| matches!(e, Off { .. }) && (release..=release + 16 * 48).contains(t))
    );
}

#[test]
fn steady_pitch_stays_centered() {
    for key in [40, 45, 50, 55, 59, 64, 69] {
        let events = bent(&tone(key, 0.2), 0.4, 64);
        assert!(
            !events
                .iter()
                .any(|(_, e)| matches!(e, Event::PitchBend { .. })),
            "{key} {events:?}"
        );
    }
}
