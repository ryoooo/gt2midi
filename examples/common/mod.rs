// Offline 48 kHz to 24 kHz conversion with FIR delay compensation.
pub fn hop(samples: &[f32], frame: usize) -> [f32; 128] {
    std::array::from_fn(|i| {
        let j = frame * 256 + i * 2;
        if j >= samples.len() {
            return 0.;
        }
        // Centered 41-tap half-band FIR, matching scipy resample_poly(1, 2).
        // Live use must account for 20 samples of lookahead.
        let get = |i: usize| samples.get(i).copied().unwrap_or_default();
        let window: [f32; 41] = std::array::from_fn(|k| get((j + k).wrapping_sub(20)));
        gt2midi::model::halfband(&window)
    })
}
