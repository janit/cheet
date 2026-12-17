use cricket::{Speaker, Voice};

fn main() {
    for (name, voice) in [
        ("tones", Voice::Tones),
        ("bird", Voice::Bird),
        ("wave", Voice::Wave),
        ("bass", Voice::Bass),
        ("drums", Voice::Drums),
        ("didgeridoo", Voice::Didgeridoo),
        ("metal", Voice::Metal),
        ("morse", Voice::Morse),
        ("gfunk", Voice::GFunk),
        ("vocalese", Voice::Vocalese),
        ("ultrasonic", Voice::Ultrasonic),
        ("crickets", Voice::Crickets),
    ] {
        let speaker = Speaker::new(voice, 48000.0, voice.default_plan(), 0);
        let slots = voice.slots();
        let line: Vec<String> = [118usize, 213, 1093]
            .iter()
            .map(|&bytes| format!("{bytes} B packet {:.1} s", speaker.seconds_for(bytes)))
            .collect();
        let rate = 1093.0 * 8.0 / speaker.seconds_for(1093);
        println!(
            "{name:10} ({slots} slots): {} | {rate:.0} bit/s of packet",
            line.join(" | ")
        );
    }
}
