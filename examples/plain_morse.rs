use cricket::morse::Morse;
use cricket::Encoder;

fn main() {
    let mut args = std::env::args().skip(1);
    let text = args.next().unwrap_or_else(|| "CQ CQ DE KORSO".to_string());
    let path = args.next().unwrap_or_else(|| "plain-morse.wav".to_string());
    let rate = 48000u32;
    let morse = Morse::new(20.0, rate as f64);
    let rendered = morse.render_text(1, &text, 0.5).expect("something keyable");
    let mut samples = vec![0.0f32; rate as usize / 2];
    samples.extend(rendered.samples);
    samples.extend(vec![0.0f32; rate as usize]);
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::new();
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
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(&path, out).expect("write the wav file");
    println!("{path}");
}
