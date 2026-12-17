use cricket::{Identity, SharedKey, Speaker, Voice};

fn main() {
    let mut args = std::env::args().skip(1);
    let voice = args
        .next()
        .and_then(|name| Voice::from_name(&name))
        .unwrap_or(Voice::Tones);
    let path = args.next().unwrap_or_else(|| "cricket.wav".to_string());
    let rate = 48000u32;
    let plan = voice.default_plan();
    let messages = [
        "moro, tää on eka",
        "tsirp tsirp (open for anyone)",
        "kahvi ja sämpylä",
    ];
    let mut air = vec![0.0f32; rate as usize];
    for (n, text) in messages.iter().enumerate().take(voice.slots()) {
        let slot = n % voice.slots();
        let speaker = Speaker::new(voice, rate as f64, plan, slot);
        let identity = Identity::from_seed([n as u8 + 1; 32]);
        let packet = if n == 1 {
            identity.broadcast(1, text.as_bytes(), b"", true)
        } else {
            identity.seal(
                &SharedKey::from_passphrase("cricket demo"),
                1,
                text.as_bytes(),
                b"",
                true,
            )
        };
        let samples = speaker.frame_samples(&cricket::framing::encode(&packet));
        let start = rate as usize / 2 + n * rate as usize * 7 / 10;
        if air.len() < start + samples.len() + rate as usize {
            air.resize(start + samples.len() + rate as usize, 0.0);
        }
        for (i, s) in samples.iter().enumerate() {
            air[start + i] += s * 0.6;
        }
    }
    write_wav(&path, rate, &air);
    println!(
        "{path}: {:.1} s, {} senders at once",
        air.len() as f64 / rate as f64,
        messages.len().min(voice.slots())
    );
}

fn write_wav(path: &str, rate: u32, samples: &[f32]) {
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    let data = (samples.len() * 2) as u32;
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
    std::fs::write(path, out).expect("write the wav file");
}
