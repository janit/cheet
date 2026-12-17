use cricket::{Inbox, Listener, SharedKey, Voice};

fn main() {
    let mut args = std::env::args().skip(1);
    let voice = args
        .next()
        .and_then(|name| Voice::from_name(&name))
        .unwrap_or(Voice::Tones);
    let path = args.next().expect("a wav file");
    let passphrase = args.next().unwrap_or_else(|| "cricket demo".to_string());
    let bytes = std::fs::read(&path).expect("read the wav file");
    let rate = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as f64;
    let samples: Vec<f32> = bytes[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
        .collect();
    let mut listener = Listener::new(voice, rate, voice.default_plan(), None);
    let mut inbox = Inbox::new(Some(SharedKey::from_passphrase(&passphrase)), b"");
    for chunk in samples.chunks(128) {
        for (slot, packet) in listener.push(chunk) {
            for result in inbox.open(&packet) {
                match result {
                    Ok(m) => println!("slot {}: {}", slot + 1, String::from_utf8_lossy(&m.payload)),
                    Err(e) => println!("slot {}: refused {e:?}", slot + 1),
                }
            }
        }
    }
}
