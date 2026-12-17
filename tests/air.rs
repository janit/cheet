use cricket::{BandPlan, Identity, Inbox, Listener, SharedKey, Speaker, Voice};
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

const RATE: f64 = 48000.0;

struct Sender {
    identity: Identity,
    slot: usize,
    start_seconds: f64,
    gain: f32,
    text: String,
}

fn room(
    voice: Voice,
    senders: &[Sender],
    plan: BandPlan,
    noise: f32,
    echo: bool,
    seed: u64,
) -> Vec<f32> {
    let mut rng = StdRng::seed_from_u64(seed);
    let mut air: Vec<f32> = Vec::new();
    for sender in senders {
        let speaker = Speaker::new(voice, RATE, plan, sender.slot);
        let packet = sender.identity.seal(
            &SharedKey::from_passphrase("testi"),
            1,
            sender.text.as_bytes(),
            b"",
            true,
        );
        let samples = speaker.frame_samples(&cricket::framing::encode(&packet));
        let start = (sender.start_seconds * RATE) as usize;
        if air.len() < start + samples.len() + RATE as usize {
            air.resize(start + samples.len() + RATE as usize, 0.0);
        }
        for (i, s) in samples.iter().enumerate() {
            air[start + i] += s * sender.gain;
        }
    }
    if echo {
        let delay = (0.015 * RATE) as usize;
        for i in (delay..air.len()).rev() {
            air[i] += 0.3 * air[i - delay];
        }
    }
    for x in air.iter_mut() {
        *x += noise * (rng.gen::<f32>() * 2.0 - 1.0);
    }
    air
}

fn listen(
    voice: Voice,
    air: &[f32],
    rate: f64,
    plan: BandPlan,
    own_slot: Option<usize>,
) -> Vec<(usize, String)> {
    let mut listener = Listener::new(voice, rate, plan, own_slot);
    let mut inbox = Inbox::new(Some(SharedKey::from_passphrase("testi")), b"");
    let mut heard = Vec::new();
    for chunk in air.chunks(128) {
        for (slot, packet) in listener.push(chunk) {
            for message in inbox.open(&packet).into_iter().flatten() {
                heard.push((slot, String::from_utf8(message.payload).unwrap()));
            }
        }
    }
    heard.sort();
    heard
}

fn sender(seed: u8, slot: usize, start_seconds: f64, gain: f32, text: &str) -> Sender {
    Sender {
        identity: Identity::from_seed([seed; 32]),
        slot,
        start_seconds,
        gain,
        text: text.to_string(),
    }
}

#[test]
fn one_sender_in_a_quiet_room_is_heard() {
    let plan = BandPlan::channel(2);
    let air = room(
        Voice::Tones,
        &[sender(1, 2, 0.3, 0.5, "moro")],
        plan,
        0.0,
        false,
        1,
    );
    assert_eq!(
        listen(Voice::Tones, &air, RATE, plan, None),
        vec![(2, "moro".to_string())]
    );
}

#[test]
fn a_cacophony_of_three_senders_next_to_my_own_loud_speaker_is_all_heard() {
    let plan = BandPlan::channel(2);
    let senders = [
        sender(1, 0, 0.0, 2.0, "I am the receiver's own speaker"),
        sender(2, 1, 0.21, 0.3, "Talon tuoppi 650"),
        sender(3, 2, 0.57, 0.08, "Kahvi ja sampyla 550"),
        sender(4, 3, 1.13, 0.15, "Biljarditunti 1200"),
    ];
    let air = room(Voice::Tones, &senders, plan, 0.02, true, 2);
    assert_eq!(
        listen(Voice::Tones, &air, RATE, plan, Some(0)),
        vec![
            (1, "Talon tuoppi 650".to_string()),
            (2, "Kahvi ja sampyla 550".to_string()),
            (3, "Biljarditunti 1200".to_string()),
        ]
    );
}

#[test]
fn a_receiver_at_a_different_sample_rate_still_hears() {
    let plan = BandPlan::channel(3);
    let air = room(
        Voice::Tones,
        &[sender(5, 1, 0.4, 0.4, "eri naytetaajuus")],
        plan,
        0.01,
        false,
        3,
    );
    let ratio = 44100.0 / RATE;
    let resampled: Vec<f32> = (0..((air.len() as f64) * ratio) as usize)
        .map(|n| {
            let t = n as f64 / ratio;
            let i = t as usize;
            let f = (t - i as f64) as f32;
            air[i] * (1.0 - f) + air.get(i + 1).copied().unwrap_or(0.0) * f
        })
        .collect();
    assert_eq!(
        listen(Voice::Tones, &resampled, 44100.0, plan, None),
        vec![(1, "eri naytetaajuus".to_string())]
    );
}

#[test]
fn silence_and_noise_produce_no_messages() {
    let plan = BandPlan::channel(2);
    let mut rng = StdRng::seed_from_u64(9);
    let air: Vec<f32> = (0..(RATE as usize * 20))
        .map(|_| 0.3 * (rng.gen::<f32>() * 2.0 - 1.0))
        .collect();
    assert!(listen(Voice::Tones, &air, RATE, plan, None).is_empty());
    assert!(listen(Voice::Bird, &air, RATE, Voice::Bird.default_plan(), None).is_empty());
}

#[test]
fn my_own_speaker_can_be_28_db_louder_than_my_neighbour() {
    let plan = BandPlan::channel(2);
    let senders = [
        sender(
            1,
            0,
            0.0,
            8.0,
            "own speaker, own speaker, own speaker, own speaker",
        ),
        sender(2, 1, 0.2, 0.3, "naapuri"),
    ];
    let air = room(Voice::Tones, &senders, plan, 0.0, true, 4);
    assert_eq!(
        listen(Voice::Tones, &air, RATE, plan, Some(0)),
        vec![(1, "naapuri".to_string())]
    );
}

#[test]
fn a_flock_of_birds_is_all_heard() {
    let plan = Voice::Bird.default_plan();
    assert_eq!(plan.slots(), 4);
    let senders = [
        sender(1, 0, 0.0, 1.0, "own song"),
        sender(2, 1, 0.33, 0.3, "tsirp"),
        sender(3, 2, 1.71, 0.1, "piip piip"),
        sender(4, 3, 0.9, 0.2, "viu viu"),
    ];
    let air = room(Voice::Bird, &senders, plan, 0.01, true, 5);
    assert_eq!(
        listen(Voice::Bird, &air, RATE, plan, Some(0)),
        vec![
            (1, "tsirp".to_string()),
            (2, "piip piip".to_string()),
            (3, "viu viu".to_string())
        ]
    );
}

#[test]
fn one_bird_in_a_quiet_room() {
    let plan = Voice::Bird.default_plan();
    let air = room(
        Voice::Bird,
        &[sender(2, 1, 0.3, 0.5, "tsirp")],
        plan,
        0.0,
        false,
        6,
    );
    assert_eq!(
        listen(Voice::Bird, &air, RATE, plan, None),
        vec![(1, "tsirp".to_string())]
    );
}

#[test]
fn an_inaudible_cacophony_above_17_khz_is_all_heard() {
    let plan = Voice::Ultrasonic.default_plan();
    assert!(plan.slots() >= 6, "{} slots", plan.slots());
    let texts = ["ylä", "ääni", "kuulumaton"];
    let senders: Vec<Sender> = (0..3)
        .map(|n| {
            sender(
                n as u8 + 1,
                n * 2,
                0.2 + 0.37 * n as f64,
                0.4 - 0.1 * n as f32,
                texts[n],
            )
        })
        .collect();
    let air = room(Voice::Ultrasonic, &senders, plan, 0.01, true, 41);
    let expected: Vec<(usize, String)> = (0..3).map(|n| (n * 2, texts[n].to_string())).collect();
    assert_eq!(listen(Voice::Ultrasonic, &air, RATE, plan, None), expected);
}

#[test]
fn a_sender_starting_at_any_moment_is_heard() {
    for voice in [Voice::Tones, Voice::Bird, Voice::Wave] {
        let plan = voice.default_plan();
        for ms in (300..340).step_by(3) {
            let air = room(
                voice,
                &[sender(2, 1, ms as f64 / 1000.0, 0.5, "tsirp")],
                plan,
                0.005,
                false,
                ms,
            );
            assert_eq!(
                listen(voice, &air, RATE, plan, None),
                vec![(1, "tsirp".to_string())],
                "{voice:?} starting at {ms} ms"
            );
        }
    }
}

#[test]
fn wave_in_a_quiet_room() {
    let plan = Voice::Wave.default_plan();
    assert_eq!(plan.slots(), 6);
    let text = "Talon tuoppi 650, kahvi ja sampyla 550, biljarditunti 1200";
    let air = room(
        Voice::Wave,
        &[sender(1, 3, 0.3, 0.5, text)],
        plan,
        0.0,
        false,
        11,
    );
    assert_eq!(
        listen(Voice::Wave, &air, RATE, plan, None),
        vec![(3, text.to_string())]
    );
}

#[test]
fn a_wave_cacophony_next_to_my_own_loud_speaker_is_all_heard() {
    let plan = Voice::Wave.default_plan();
    let senders = [
        sender(
            1,
            0,
            0.0,
            2.0,
            "I am the receiver's own speaker, singing a long song",
        ),
        sender(2, 1, 0.21, 0.3, "Talon tuoppi 650"),
        sender(3, 2, 0.57, 0.08, "Kahvi ja sampyla 550"),
        sender(4, 4, 1.13, 0.15, "Biljarditunti 1200"),
        sender(5, 5, 0.4, 0.2, "Koko baarin kierros 8500"),
    ];
    let air = room(Voice::Wave, &senders, plan, 0.02, true, 12);
    assert_eq!(
        listen(Voice::Wave, &air, RATE, plan, Some(0)),
        vec![
            (1, "Talon tuoppi 650".to_string()),
            (2, "Kahvi ja sampyla 550".to_string()),
            (4, "Biljarditunti 1200".to_string()),
            (5, "Koko baarin kierros 8500".to_string()),
        ]
    );
}

#[test]
fn wave_at_a_different_sample_rate() {
    let plan = Voice::Wave.default_plan();
    let air = room(
        Voice::Wave,
        &[sender(5, 2, 0.4, 0.4, "eri naytetaajuus")],
        plan,
        0.01,
        true,
        13,
    );
    let ratio = 44100.0 / RATE;
    let resampled: Vec<f32> = (0..((air.len() as f64) * ratio) as usize)
        .map(|n| {
            let t = n as f64 / ratio;
            let i = t as usize;
            let f = (t - i as f64) as f32;
            air[i] * (1.0 - f) + air.get(i + 1).copied().unwrap_or(0.0) * f
        })
        .collect();
    assert_eq!(
        listen(Voice::Wave, &resampled, 44100.0, plan, None),
        vec![(2, "eri naytetaajuus".to_string())]
    );
}

#[test]
fn wave_tolerates_my_own_speaker_28_db_louder_than_my_neighbour() {
    let plan = Voice::Wave.default_plan();
    let senders = [
        sender(
            1,
            0,
            0.0,
            8.0,
            "own speaker, own speaker, own speaker, own speaker",
        ),
        sender(2, 1, 0.2, 0.3, "naapuri"),
    ];
    let air = room(Voice::Wave, &senders, plan, 0.0, true, 14);
    assert_eq!(
        listen(Voice::Wave, &air, RATE, plan, Some(0)),
        vec![(1, "naapuri".to_string())]
    );
}

fn reverberant(air: &[f32]) -> Vec<f32> {
    let mut out = air.to_vec();
    for (delay_ms, gain) in [(31.0, 0.5f32), (73.0, 0.35), (150.0, 0.2), (260.0, 0.1)] {
        let delay = (delay_ms / 1000.0 * RATE) as usize;
        for i in delay..air.len() {
            out[i] += gain * air[i - delay];
        }
    }
    out
}

#[test]
fn bass_through_a_booming_room_is_heard() {
    let plan = Voice::Bass.default_plan();
    assert_eq!(plan.slots(), 3);
    let senders = [
        sender(1, 0, 0.3, 0.5, "pubi sulkee 10 min"),
        sender(2, 2, 0.9, 0.2, "viimeinen kierros"),
    ];
    let air = reverberant(&room(Voice::Bass, &senders, plan, 0.02, false, 21));
    assert_eq!(
        listen(Voice::Bass, &air, RATE, plan, None),
        vec![
            (0, "pubi sulkee 10 min".to_string()),
            (2, "viimeinen kierros".to_string())
        ]
    );
}

#[test]
fn bass_at_a_different_sample_rate() {
    let plan = Voice::Bass.default_plan();
    let air = room(
        Voice::Bass,
        &[sender(5, 1, 0.4, 0.4, "bassoa")],
        plan,
        0.01,
        false,
        22,
    );
    let ratio = 44100.0 / RATE;
    let resampled: Vec<f32> = (0..((air.len() as f64) * ratio) as usize)
        .map(|n| {
            let t = n as f64 / ratio;
            let i = t as usize;
            let f = (t - i as f64) as f32;
            air[i] * (1.0 - f) + air.get(i + 1).copied().unwrap_or(0.0) * f
        })
        .collect();
    assert_eq!(
        listen(Voice::Bass, &resampled, 44100.0, plan, None),
        vec![(1, "bassoa".to_string())]
    );
}

#[test]
fn each_instrument_alone_in_a_quiet_room() {
    for voice in [
        Voice::Drums,
        Voice::Didgeridoo,
        Voice::Metal,
        Voice::GFunk,
        Voice::Vocalese,
        Voice::Crickets,
    ] {
        let plan = voice.default_plan();
        for slot in 0..voice.slots() {
            let air = room(
                voice,
                &[sender(3, slot, 0.37, 0.5, "soittaa")],
                plan,
                0.0,
                false,
                31,
            );
            assert_eq!(
                listen(voice, &air, RATE, plan, None),
                vec![(slot, "soittaa".to_string())],
                "{voice:?} slot {slot}"
            );
        }
    }
}

#[test]
fn every_player_at_once_in_an_echoing_room() {
    for voice in [Voice::Didgeridoo, Voice::GFunk, Voice::Crickets] {
        let plan = voice.default_plan();
        let texts = [
            "eka soittaja",
            "toka soittaja",
            "kolmas soittaja",
            "neljas soittaja",
        ];
        let senders: Vec<Sender> = (0..voice.slots())
            .map(|slot| {
                sender(
                    slot as u8 + 1,
                    slot,
                    0.2 + 0.31 * slot as f64,
                    0.4 - 0.1 * slot as f32,
                    texts[slot],
                )
            })
            .collect();
        let air = room(voice, &senders, plan, 0.01, true, 32);
        let expected: Vec<(usize, String)> = (0..voice.slots())
            .map(|slot| (slot, texts[slot].to_string()))
            .collect();
        assert_eq!(listen(voice, &air, RATE, plan, None), expected, "{voice:?}");
    }
}

#[test]
fn morse_at_several_speeds_with_several_operators() {
    for wpm in [15.0, 25.0, 40.0] {
        let morse = cricket::morse::Morse::new(wpm, RATE);
        let key = SharedKey::from_passphrase("testi");
        let texts = ["CQ", "73"];
        let mut air = vec![0.0f32; (RATE * 2.0) as usize];
        for (n, text) in texts.iter().enumerate() {
            let speaker = Speaker::with_encoder(morse.encoder(), n * 2);
            let packet =
                Identity::from_seed([n as u8 + 1; 32]).seal(&key, 1, text.as_bytes(), b"", true);
            let samples = speaker.frame_samples(&cricket::framing::encode(&packet));
            let start = (RATE * (0.3 + 0.8 * n as f64)) as usize;
            if air.len() < start + samples.len() + RATE as usize {
                air.resize(start + samples.len() + RATE as usize, 0.0);
            }
            for (i, s) in samples.iter().enumerate() {
                air[start + i] += s * (0.5 - 0.2 * n as f32);
            }
        }
        let delay = (0.015 * RATE) as usize;
        for i in (delay..air.len()).rev() {
            air[i] += 0.3 * air[i - delay];
        }
        let mut listener = Listener::with_decoder(morse.decoder(None));
        let mut inbox = Inbox::new(Some(key), b"");
        let mut heard = Vec::new();
        for chunk in air.chunks(128) {
            for (slot, packet) in listener.push(chunk) {
                for message in inbox.open(&packet).into_iter().flatten() {
                    heard.push((slot, String::from_utf8(message.payload).unwrap()));
                }
            }
        }
        heard.sort();
        assert_eq!(
            heard,
            vec![(0, "CQ".to_string()), (2, "73".to_string())],
            "{wpm} words per minute"
        );
    }
}
