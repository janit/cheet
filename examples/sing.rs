use cricket::{Identity, SharedKey, Speaker, Voice};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 6 {
        eprintln!("usage: sing tones|bird SLOT PASSPHRASE DICTIONARY_FILE PAYLOAD_FILE OUT.wav");
        std::process::exit(2);
    }
    let voice = Voice::from_name(&args[0]).unwrap_or(Voice::Tones);
    let slot: usize = args[1].parse().expect("a slot number");
    let dictionary = std::fs::read(&args[3]).expect("read the dictionary");
    let payload = std::fs::read(&args[4]).expect("read the payload");
    let identity = Identity::from_seed([42; 32]);
    let packet = if args[2].is_empty() {
        identity.broadcast(1, &payload, &dictionary, true)
    } else {
        identity.seal(
            &SharedKey::from_passphrase(&args[2]),
            1,
            &payload,
            &dictionary,
            true,
        )
    };
    let rate = 48000u32;
    let speaker = Speaker::new(voice, rate as f64, voice.default_plan(), slot);
    let mut samples = vec![0.0f32; rate as usize / 2];
    samples.extend(speaker.frame_samples(&cricket::framing::encode(&packet)));
    samples.extend(vec![0.0f32; rate as usize]);
    std::fs::write(&args[5], wav(rate, &samples)).expect("write the wav file");
    println!(
        "{}: packet {} bytes, {:.1} s",
        args[5],
        packet.len(),
        samples.len() as f64 / rate as f64
    );
}

fn wav(rate: u32, samples: &[f32]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}
