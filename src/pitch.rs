//! Pitch detection and equal-temperament note conversion.

const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[derive(Debug, Clone, Copy)]
pub struct Pitch {
    pub frequency: f32,
    pub clarity: f32,
}

#[derive(Debug, Clone)]
pub struct Note {
    pub name: &'static str,
    pub octave: i32,
    pub frequency: f32,
    pub cents: f32,
}

/// Detect the fundamental frequency using the YIN difference function.
///
/// `threshold` is normally between 0.10 and 0.20. Lower values reject more
/// ambiguous sounds; higher values accept noisier ones.
pub fn detect_pitch(
    samples: &[f32],
    sample_rate: f32,
    min_frequency: f32,
    max_frequency: f32,
    threshold: f32,
) -> Option<Pitch> {
    if samples.len() < 4
        || !sample_rate.is_finite()
        || !min_frequency.is_finite()
        || !max_frequency.is_finite()
        || !threshold.is_finite()
        || sample_rate <= 0.0
        || min_frequency <= 0.0
        || max_frequency <= min_frequency
        || !(0.0..1.0).contains(&threshold)
    {
        return None;
    }

    let mean = samples.iter().sum::<f32>() / samples.len() as f32;
    let centered: Vec<f32> = samples.iter().map(|sample| sample - mean).collect();
    let rms =
        (centered.iter().map(|sample| sample * sample).sum::<f32>() / centered.len() as f32).sqrt();
    if rms < 0.01 {
        return None;
    }

    let min_tau = (sample_rate / max_frequency).floor().max(2.0) as usize;
    let max_tau = (sample_rate / min_frequency).ceil() as usize;
    let max_tau = max_tau.min(centered.len() / 2);
    if min_tau >= max_tau {
        return None;
    }

    let mut difference = vec![0.0_f32; max_tau + 1];
    for tau in 1..=max_tau {
        difference[tau] = centered
            .iter()
            .zip(centered[tau..].iter())
            .map(|(left, right)| {
                let delta = left - right;
                delta * delta
            })
            .sum();
    }

    // Cumulative mean normalized difference function (CMNDF).
    let mut normalized = vec![1.0_f32; max_tau + 1];
    let mut running_sum = 0.0;
    for tau in 1..=max_tau {
        running_sum += difference[tau];
        normalized[tau] = if running_sum > f32::EPSILON {
            difference[tau] * tau as f32 / running_sum
        } else {
            1.0
        };
    }

    // Choose the first sufficiently periodic valley, not merely the global
    // minimum; this reduces octave errors on harmonic-rich guitar tones.
    let mut tau = min_tau;
    while tau <= max_tau {
        if normalized[tau] < threshold {
            while tau < max_tau && normalized[tau + 1] < normalized[tau] {
                tau += 1;
            }
            break;
        }
        tau += 1;
    }
    if tau > max_tau {
        return None;
    }

    let refined_tau = parabolic_interpolation(&normalized, tau);
    let frequency = sample_rate / refined_tau;
    if !frequency.is_finite() || !(min_frequency..=max_frequency).contains(&frequency) {
        return None;
    }

    Some(Pitch {
        frequency,
        clarity: (1.0 - normalized[tau]).clamp(0.0, 1.0),
    })
}

fn parabolic_interpolation(values: &[f32], index: usize) -> f32 {
    if index == 0 || index + 1 >= values.len() {
        return index as f32;
    }

    let left = values[index - 1];
    let center = values[index];
    let right = values[index + 1];
    let denominator = left - 2.0 * center + right;
    if denominator.abs() < f32::EPSILON {
        index as f32
    } else {
        index as f32 + 0.5 * (left - right) / denominator
    }
}

pub fn frequency_to_note(frequency: f32, concert_a: f32) -> Option<Note> {
    if !frequency.is_finite() || !concert_a.is_finite() || frequency <= 0.0 || concert_a <= 0.0 {
        return None;
    }

    let fractional_midi = 69.0 + 12.0 * (frequency / concert_a).log2();
    let midi = fractional_midi.round() as i32;
    let note_index = midi.rem_euclid(12) as usize;
    let octave = midi.div_euclid(12) - 1;
    let target_frequency = concert_a * 2.0_f32.powf((midi as f32 - 69.0) / 12.0);

    Some(Note {
        name: NOTE_NAMES[note_index],
        octave,
        frequency: target_frequency,
        cents: 1200.0 * (frequency / target_frequency).log2(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn sine(frequency: f32, sample_rate: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|index| (TAU * frequency * index as f32 / sample_rate).sin() * 0.5)
            .collect()
    }

    fn assert_detects(frequency: f32, sample_rate: f32, tolerance: f32) {
        let samples = sine(frequency, sample_rate, 4096);
        let pitch = detect_pitch(&samples, sample_rate, 70.0, 1_400.0, 0.15).unwrap();
        assert!(
            (pitch.frequency - frequency).abs() < tolerance,
            "expected {frequency} Hz, got {pitch:?}"
        );
        assert!(pitch.clarity > 0.9, "{pitch:?}");
    }

    #[test]
    fn detects_low_guitar_e() {
        assert_detects(82.4069, 48_000.0, 0.2);
    }

    #[test]
    fn detects_guitar_strings_at_common_sample_rates() {
        for (frequency, sample_rate) in [
            (110.0, 44_100.0),
            (146.832, 48_000.0),
            (196.0, 44_100.0),
            (246.942, 48_000.0),
            (329.628, 44_100.0),
        ] {
            assert_detects(frequency, sample_rate, 0.35);
        }
    }

    #[test]
    fn detects_harmonic_rich_a() {
        let fundamental = sine(110.0, 48_000.0, 4096);
        let second = sine(220.0, 48_000.0, 4096);
        let samples: Vec<f32> = fundamental
            .iter()
            .zip(second)
            .map(|(first, second)| first * 0.7 + second * 0.3)
            .collect();
        let pitch = detect_pitch(&samples, 48_000.0, 70.0, 1_400.0, 0.15).unwrap();
        assert!((pitch.frequency - 110.0).abs() < 0.3, "{pitch:?}");
    }

    #[test]
    fn detects_a_tone_with_deterministic_noise() {
        let mut state = 0x1234_5678_u32;
        let samples: Vec<f32> = sine(196.0, 48_000.0, 4096)
            .into_iter()
            .map(|sample| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (state as f32 / u32::MAX as f32 - 0.5) * 0.08;
                sample + noise
            })
            .collect();
        let pitch = detect_pitch(&samples, 48_000.0, 70.0, 1_400.0, 0.15).unwrap();
        assert!((pitch.frequency - 196.0).abs() < 0.5, "{pitch:?}");
    }

    #[test]
    fn silence_has_no_pitch() {
        assert!(detect_pitch(&[0.0; 4096], 48_000.0, 70.0, 1_400.0, 0.15).is_none());
    }

    #[test]
    fn rejects_quiet_and_out_of_range_signals() {
        let quiet: Vec<f32> = sine(110.0, 48_000.0, 4096)
            .into_iter()
            .map(|sample| sample * 0.001)
            .collect();
        assert!(detect_pitch(&quiet, 48_000.0, 70.0, 1_400.0, 0.15).is_none());

        let below_range = sine(55.0, 48_000.0, 4096);
        assert!(detect_pitch(&below_range, 48_000.0, 70.0, 1_400.0, 0.15).is_none());
    }

    #[test]
    fn rejects_invalid_detector_parameters() {
        let samples = sine(110.0, 48_000.0, 4096);
        for result in [
            detect_pitch(&samples, 0.0, 70.0, 1_400.0, 0.15),
            detect_pitch(&samples, f32::NAN, 70.0, 1_400.0, 0.15),
            detect_pitch(&samples, 48_000.0, 1_400.0, 70.0, 0.15),
            detect_pitch(&samples, 48_000.0, 70.0, 1_400.0, 0.0),
            detect_pitch(&samples, 48_000.0, 70.0, 1_400.0, 1.0),
        ] {
            assert!(result.is_none());
        }
    }

    #[test]
    fn converts_frequency_to_note_and_cents() {
        let a4 = frequency_to_note(440.0, 440.0).unwrap();
        assert_eq!((a4.name, a4.octave), ("A", 4));
        assert!(a4.cents.abs() < 0.001);

        let e2 = frequency_to_note(82.4069, 440.0).unwrap();
        assert_eq!((e2.name, e2.octave), ("E", 2));

        let sharp_a = frequency_to_note(445.0, 440.0).unwrap();
        assert!(sharp_a.cents > 19.0 && sharp_a.cents < 20.0);

        let flat_a = frequency_to_note(435.0, 440.0).unwrap();
        assert_eq!((flat_a.name, flat_a.octave), ("A", 4));
        assert!(flat_a.cents < -19.0 && flat_a.cents > -20.0);
    }

    #[test]
    fn uses_canonical_note_names_and_alternate_concert_pitch() {
        let f7 = frequency_to_note(2_793.826, 440.0).unwrap();
        assert_eq!((f7.name, f7.octave), ("F", 7));

        let a4 = frequency_to_note(442.0, 442.0).unwrap();
        assert_eq!((a4.name, a4.octave), ("A", 4));
        assert!(a4.cents.abs() < 0.001);
        assert!((a4.frequency - 442.0).abs() < 0.001);
    }

    #[test]
    fn rejects_invalid_note_frequencies() {
        for result in [
            frequency_to_note(0.0, 440.0),
            frequency_to_note(-82.0, 440.0),
            frequency_to_note(f32::NAN, 440.0),
            frequency_to_note(440.0, f32::INFINITY),
        ] {
            assert!(result.is_none());
        }
    }
}
