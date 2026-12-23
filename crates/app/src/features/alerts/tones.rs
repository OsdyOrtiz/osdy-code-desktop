//! Built-in tones, synthesized in memory: Gentle Shell's bundled WAVs and the
//! app's own holiday tunes.

use std::f64::consts::TAU;

const RATE: u32 = 22_050;

/// Gentle Shell's `assets/sounds/<id>.wav` (MIT, Gentle AI contributors),
/// rebuilt from its published recipe: sine tones, mono 16-bit 22 050 Hz.
/// The holiday tunes (`christmas`, `new-year`) are original to this app.
pub(super) fn builtin_wav(id: &str) -> Option<Vec<u8>> {
    let tones: &[f64] = match id {
        "success" => &[660., 880.],
        "error" => &[330., 220.],
        "attention" => &[880., 880., 880.],
        "christmas" => return Some(encode(&christmas())),
        "new-year" => return Some(encode(&new_year())),
        _ => return None,
    };
    let count = 2646usize;
    let mut samples: Vec<i16> = Vec::with_capacity(tones.len() * (count + 661));
    for &frequency in tones {
        for i in 0..count {
            let envelope = 1f64.min(i as f64 / 220.).min((count - 1 - i) as f64 / 440.);
            let t = 2. * std::f64::consts::PI * frequency * i as f64 / RATE as f64;
            samples.push((4000. * envelope * t.sin()).round() as i16);
        }
        samples.extend(std::iter::repeat_n(0, 661));
    }
    Some(encode(&samples))
}

/// Mono 16-bit PCM in a WAV container.
fn encode(samples: &[i16]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        wav.extend_from_slice(&sample.to_le_bytes());
    }
    wav
}

/// A partial of a struck note: frequency ratio, level, decay per second.
type Partial = (f64, f64, f64);

/// Slightly inharmonic, like a small bell.
const BELL: [Partial; 4] = [
    (1., 1., 2.6),
    (2., 0.5, 4.),
    (3.01, 0.28, 6.5),
    (4.2, 0.14, 10.),
];
/// The jingle ring's high, short rattle; ratios over 1 kHz.
const SLEIGH: [Partial; 3] = [(5.3, 1., 26.), (6.7, 0.8, 30.), (8.1, 0.6, 34.)];
/// A rounder, music-box voice.
const MUSIC_BOX: [Partial; 3] = [(1., 1., 3.2), (3., 0.22, 7.), (5., 0.08, 12.)];
const THUMP: [Partial; 2] = [(1., 1., 9.), (1.6, 0.5, 14.)];

fn pitch(midi: u8) -> f64 {
    440. * 2f64.powf((f64::from(midi) - 69.) / 12.)
}

/// Add a note struck `at` seconds, ringing until the tune ends.
fn strike(mix: &mut [f64], at: f64, frequency: f64, level: f64, voice: &[Partial]) {
    let start = (at * f64::from(RATE)) as usize;
    for (i, sample) in mix[start..].iter_mut().enumerate() {
        let t = i as f64 / f64::from(RATE);
        let attack = (t / 0.004).min(1.);
        for &(ratio, gain, decay) in voice {
            *sample +=
                level * attack * gain * (-decay * t).exp() * (TAU * frequency * ratio * t).sin();
        }
    }
}

/// Level the mix and fade its last tenth, so it never clips or clicks.
fn master(mix: &[f64]) -> Vec<i16> {
    let peak = mix
        .iter()
        .fold(f64::MIN_POSITIVE, |peak, s| peak.max(s.abs()));
    let fade = mix.len() as f64 / 10.;
    mix.iter()
        .enumerate()
        .map(|(i, s)| {
            let out = ((mix.len() - 1 - i) as f64 / fade).min(1.);
            (9000. * out * s / peak).round() as i16
        })
        .collect()
}

fn silence(seconds: f64) -> Vec<f64> {
    vec![0.; (seconds * f64::from(RATE)) as usize]
}

/// A bright bell tune in G over sleigh bells.
fn christmas() -> Vec<i16> {
    const STEP: f64 = 0.17;
    // (step, note)
    const TUNE: [(u8, u8); 18] = [
        (0, 79),
        (2, 83),
        (3, 81),
        (4, 86),
        (6, 83),
        (8, 84),
        (9, 83),
        (10, 81),
        (11, 78),
        (12, 79),
        (14, 76),
        (16, 84),
        (17, 83),
        (18, 81),
        (20, 86),
        (22, 90),
        (24, 91),
        (24, 83),
    ];
    const BASS: [(u8, u8); 7] = [
        (0, 55),
        (4, 59),
        (8, 60),
        (12, 52),
        (16, 57),
        (20, 62),
        (24, 55),
    ];
    let mut mix = silence(6.2);
    for (step, note) in TUNE {
        strike(&mut mix, f64::from(step) * STEP, pitch(note), 1., &BELL);
    }
    for (step, note) in BASS {
        strike(&mut mix, f64::from(step) * STEP, pitch(note), 0.5, &BELL);
    }
    for step in 0..13u8 {
        let level = if step % 2 == 0 { 0.3 } else { 0.18 };
        strike(&mut mix, f64::from(step) * 2. * STEP, 1000., level, &SLEIGH);
    }
    master(&mix)
}

/// The star whistles up, bursts, and a music box answers in A.
fn new_year() -> Vec<i16> {
    /// The scene's star climbs for the same time.
    const CLIMB: f64 = 0.75;
    const BEAT: f64 = 0.24;
    // (beat, note)
    const TUNE: [(u8, u8); 14] = [
        (1, 69),
        (2, 73),
        (3, 76),
        (5, 81),
        (7, 80),
        (8, 76),
        (10, 78),
        (11, 81),
        (12, 83),
        (14, 80),
        (16, 85),
        (18, 81),
        (18, 88),
        (18, 93),
    ];
    const BASS: [(u8, u8); 5] = [(1, 45), (6, 52), (10, 50), (14, 52), (18, 45)];
    let mut mix = silence(7.);
    let rise = (CLIMB * f64::from(RATE)) as usize;
    for (i, sample) in mix[..rise].iter_mut().enumerate() {
        let t = i as f64 / f64::from(RATE);
        // 500 Hz sweeping up to 1700 Hz.
        let phase = 500. * t + 600. * t * t / CLIMB;
        *sample += 0.22 * (std::f64::consts::PI * t / CLIMB).sin() * (TAU * phase).sin();
    }
    strike(&mut mix, CLIMB, 85., 1.1, &THUMP);
    for i in 0..9u8 {
        let at = CLIMB + 0.04 + 0.06 * f64::from(i);
        let frequency = 1000. - 45. * f64::from(i * 5 % 9);
        strike(&mut mix, at, frequency, 0.14, &SLEIGH);
    }
    for (beat, note) in TUNE {
        strike(
            &mut mix,
            CLIMB + f64::from(beat) * BEAT,
            pitch(note),
            0.8,
            &MUSIC_BOX,
        );
    }
    for (beat, note) in BASS {
        strike(
            &mut mix,
            CLIMB + f64::from(beat) * BEAT,
            pitch(note),
            0.6,
            &MUSIC_BOX,
        );
    }
    master(&mix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_tones_match_gentle_shell_sizes() {
        assert_eq!(builtin_wav("success").unwrap().len(), 13_272);
        assert_eq!(builtin_wav("error").unwrap().len(), 13_272);
        assert_eq!(builtin_wav("attention").unwrap().len(), 19_886);
        assert!(builtin_wav("other").is_none());
        assert_eq!(&builtin_wav("success").unwrap()[..4], b"RIFF");
    }

    fn samples(wav: &[u8]) -> Vec<i16> {
        wav[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| i16::from_le_bytes(b))
            .collect()
    }

    /// The holiday tunes share the encoder; the bundled tones keep their audio.
    #[test]
    fn builtin_tones_keep_their_header_and_samples() {
        const AT: [usize; 7] = [0, 10, 100, 1000, 2646, 3317, 4307];
        for (id, data, expected) in [
            ("success", 13_228u32, [0, 173, -78, -1658, 0, 108, -2158]),
            ("error", 13_228, [0, 147, 39, -848, 0, 107, -568]),
            ("attention", 19_842, [0, 108, -104, -2158, 0, 108, -2158]),
        ] {
            let wav = builtin_wav(id).unwrap();
            assert_eq!(wav[4..8], (36 + data).to_le_bytes());
            assert_eq!(&wav[8..24], b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
            assert_eq!(wav[24..28], 22_050u32.to_le_bytes());
            assert_eq!(wav[28..32], 44_100u32.to_le_bytes());
            assert_eq!(&wav[32..40], b"\x02\0\x10\0data");
            assert_eq!(wav[40..44], data.to_le_bytes());
            let samples = samples(&wav);
            assert_eq!(AT.map(|i| samples[i]), expected, "{id}");
        }
    }

    #[test]
    fn holiday_tunes_are_distinct_audible_and_end_silent_before_the_deadline() {
        let tunes = ["christmas", "new-year"].map(|id| builtin_wav(id).expect(id));
        assert_ne!(tunes[0], tunes[1]);
        for wav in &tunes {
            assert_eq!(&wav[..4], b"RIFF");
            let samples = samples(wav);
            assert_eq!(wav[40..44], ((samples.len() * 2) as u32).to_le_bytes());
            // The player stops at 11 s, start-up included.
            let seconds = samples.len() / RATE as usize;
            assert!((4..9).contains(&seconds), "{seconds} s");
            let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
            assert!((8000..=9000).contains(&peak), "peak {peak}");
            assert_eq!(samples.last(), Some(&0));
        }
    }
}
