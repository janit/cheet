use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use crate::frame;
use crate::port::{Decoder, Encoder, Heard, HeardKind, Rendered};
use sha2::{Digest, Sha256};

pub const PITCHES_HZ: [f64; 6] = [600.0, 700.0, 800.0, 900.0, 1000.0, 1100.0];
pub const DEFAULT_WPM: f64 = 20.0;
const LEAD_IN: &str = "VVV CRICKET ";
const MARKER: &str = "CRICKET";
const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const RAMP_SECONDS: f64 = 0.005;
const START: char = '\u{2}';
const END: char = '\u{3}';
const MORE_CODES: [(char, &str); 22] = [
    ('.', ".-.-.-"),
    (',', "--..--"),
    ('?', "..--.."),
    ('\'', ".----."),
    ('!', "-.-.--"),
    ('/', "-..-."),
    ('(', "-.--."),
    (')', "-.--.-"),
    ('&', ".-..."),
    (':', "---..."),
    (';', "-.-.-."),
    ('=', "-...-"),
    ('-', "-....-"),
    ('_', "..--.-"),
    ('"', ".-..-."),
    ('$', "...-..-"),
    ('@', ".--.-."),
    ('Ä', ".-.-"),
    ('Ö', "---."),
    ('Å', ".--.-"),
    (START, "-.-.-"),
    (END, ".-.-."),
];
const BUSY_SECONDS: f64 = 3.0;

const CODES: [(char, &str); 36] = [
    ('A', ".-"),
    ('B', "-..."),
    ('C', "-.-."),
    ('D', "-.."),
    ('E', "."),
    ('F', "..-."),
    ('G', "--."),
    ('H', "...."),
    ('I', ".."),
    ('J', ".---"),
    ('K', "-.-"),
    ('L', ".-.."),
    ('M', "--"),
    ('N', "-."),
    ('O', "---"),
    ('P', ".--."),
    ('Q', "--.-"),
    ('R', ".-."),
    ('S', "..."),
    ('T', "-"),
    ('U', "..-"),
    ('V', "...-"),
    ('W', ".--"),
    ('X', "-..-"),
    ('Y', "-.--"),
    ('Z', "--.."),
    ('0', "-----"),
    ('1', ".----"),
    ('2', "..---"),
    ('3', "...--"),
    ('4', "....-"),
    ('5', "....."),
    ('6', "-...."),
    ('7', "--..."),
    ('8', "---.."),
    ('9', "----."),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Morse {
    wpm: f64,
    rate: f64,
}

impl Morse {
    pub fn new(wpm: f64, sample_rate: f64) -> Self {
        Self {
            wpm: wpm.clamp(5.0, 100.0),
            rate: sample_rate,
        }
    }

    pub fn wpm(&self) -> f64 {
        self.wpm
    }

    pub fn encoder(self) -> Box<dyn Encoder> {
        Box::new(self)
    }

    pub fn decoder(self, own_slot: Option<usize>) -> Box<dyn Decoder> {
        Box::new(MorseDecoder::new(self, own_slot))
    }

    fn unit(&self) -> f64 {
        1.2 / self.wpm * self.rate
    }
}

pub fn to_base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut acc = 0u32;
    let mut held = 0;
    for &b in bytes {
        acc = (acc << 8) | b as u32;
        held += 8;
        while held >= 5 {
            held -= 5;
            out.push(BASE32[((acc >> held) & 31) as usize] as char);
        }
        acc &= (1 << held) - 1;
    }
    if held > 0 {
        out.push(BASE32[((acc << (5 - held)) & 31) as usize] as char);
    }
    out
}

pub fn from_base32(text: &str, count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(count);
    let mut acc = 0u32;
    let mut held = 0;
    for c in text.bytes() {
        let value = BASE32.iter().position(|&b| b == c).unwrap_or(0) as u32;
        acc = (acc << 5) | value;
        held += 5;
        if held >= 8 && out.len() < count {
            held -= 8;
            out.push(((acc >> held) & 0xff) as u8);
        }
        acc &= (1 << held) - 1;
    }
    out
}

fn chars_for(bytes: usize) -> usize {
    (bytes * 8).div_ceil(5)
}

fn code(c: char) -> Option<&'static str> {
    CODES
        .iter()
        .chain(&MORE_CODES)
        .find(|(k, _)| *k == c)
        .map(|(_, v)| *v)
}

fn letter(pattern: &str) -> Option<char> {
    CODES
        .iter()
        .chain(&MORE_CODES)
        .find(|(_, v)| *v == pattern)
        .map(|(k, _)| *k)
}

pub fn keyable(text: &str) -> String {
    let upper: String = text
        .to_uppercase()
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|&c| c == ' ' || (c != START && c != END && code(c).is_some()))
        .collect();
    upper
        .split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn with_hashes(text: &str) -> String {
    let hash = text_hash(text);
    format!("{hash} = {text} = {hash}")
}

fn check_hashes(heard: &str) -> (String, HeardKind) {
    let words: Vec<&str> = heard.split(' ').collect();
    let n = words.len();
    if n < 5 || words[1] != "=" || words[n - 2] != "=" {
        return (heard.to_string(), HeardKind::GarbledPlainText);
    }
    let text = words[2..n - 2].join(" ");
    let hash = text_hash(&text);
    let kind = if words[0] == hash && words[n - 1] == hash {
        HeardKind::PlainText
    } else {
        HeardKind::GarbledPlainText
    };
    (text, kind)
}

fn text_hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    to_base32(&digest[..3])[..4].to_string()
}

fn units(elements: &[(bool, usize)]) -> usize {
    elements.iter().map(|e| e.1).sum()
}

fn keying(text: &str) -> Vec<(bool, usize)> {
    let mut out = Vec::new();
    for (w, word) in text.split(' ').filter(|w| !w.is_empty()).enumerate() {
        if w > 0 {
            out.push((false, 7));
        }
        for (c, ch) in word.chars().enumerate() {
            if c > 0 {
                out.push((false, 3));
            }
            for (e, element) in code(ch)
                .expect("only letters and digits are keyed")
                .chars()
                .enumerate()
            {
                if e > 0 {
                    out.push((false, 1));
                }
                out.push((true, if element == '.' { 1 } else { 3 }));
            }
        }
    }
    out
}

impl Morse {
    fn key(
        &self,
        slot: usize,
        elements: &[(bool, usize)],
        data_units: usize,
        level: f32,
    ) -> Rendered {
        let unit = self.unit();
        let end = (units(elements) as f64 * unit).round() as usize;
        let mut samples = vec![0.0f32; end + (7.0 * unit) as usize];
        let ramp = RAMP_SECONDS * self.rate;
        let hz = PITCHES_HZ[slot];
        let mut at = 0usize;
        for &(on, units) in elements {
            let length = (units as f64 * unit).round() as usize;
            if on {
                for n in 0..length {
                    let edge = ((n.min(length - 1 - n)) as f64 / ramp).min(1.0);
                    let shaped = (1.0 - (PI * edge).cos()) / 2.0;
                    let t = (at + n) as f64 / self.rate;
                    samples[at + n] = level * (shaped * (TAU * hz * t).sin()) as f32;
                }
            }
            at += length;
        }
        Rendered {
            samples,
            data_start: (data_units as f64 * unit).round() as usize,
            end,
        }
    }
}

impl Encoder for Morse {
    fn name(&self) -> &str {
        "morse"
    }

    fn slots(&self) -> usize {
        PITCHES_HZ.len()
    }

    fn band(&self, slot: usize) -> (f64, f64) {
        (PITCHES_HZ[slot], PITCHES_HZ[slot])
    }

    fn render(&self, slot: usize, frame_bytes: &[u8], level: f32) -> Rendered {
        let lead = keying(LEAD_IN);
        let mut elements = lead.clone();
        elements.push((false, 7));
        elements.extend(keying(&to_base32(frame_bytes)));
        self.key(slot, &elements, units(&lead) + 7, level)
    }

    fn render_text(&self, slot: usize, text: &str, level: f32) -> Option<Rendered> {
        let text = keyable(text);
        if text.is_empty() {
            return None;
        }
        let start = keying(&START.to_string());
        let mut elements = start.clone();
        elements.push((false, 7));
        elements.extend(keying(&with_hashes(&text)));
        elements.push((false, 7));
        elements.extend(keying(&END.to_string()));
        Some(self.key(slot, &elements, units(&start) + 7, level))
    }

    fn seconds_for_text(&self, text: &str) -> Option<f64> {
        let text = keyable(text);
        if text.is_empty() {
            return None;
        }
        let total = units(&keying(&format!("{START} {} {END}", with_hashes(&text)))) + 7;
        Some(total as f64 * 1.2 / self.wpm)
    }
    fn seconds_for(&self, frame_bytes: usize) -> f64 {
        let average_units = CODES[..26]
            .iter()
            .chain(&CODES[28..34])
            .map(|(_, code)| {
                code.chars()
                    .map(|e| if e == '.' { 2 } else { 4 })
                    .sum::<usize>()
                    + 2
            })
            .sum::<usize>() as f64
            / 32.0;
        let lead: usize = keying(LEAD_IN).iter().map(|e| e.1).sum::<usize>() + 7;
        (lead as f64 + chars_for(frame_bytes) as f64 * average_units) * 1.2 / self.wpm
            + 7.0 * 1.2 / self.wpm
    }
}

struct Slot {
    on: bool,
    run: usize,
    pattern: String,
    text: String,
    collecting: Option<String>,
    plain: Option<String>,
    finished_plain: Option<(String, HeardKind)>,
    floor: f64,
    peak: f64,
    last_on: f64,
}

struct MorseDecoder {
    morse: Morse,
    own_slot: Option<usize>,
    window: usize,
    hop: usize,
    since_hop: usize,
    samples: VecDeque<f32>,
    count: u64,
    shape: Vec<f64>,
    slots: Vec<Slot>,
}

impl MorseDecoder {
    fn new(morse: Morse, own_slot: Option<usize>) -> Self {
        let unit = morse.unit();
        let window = (unit.max(0.01 * morse.rate)).round() as usize;
        Self {
            morse,
            own_slot,
            window,
            hop: ((unit / 4.0).round() as usize).max(1),
            since_hop: 0,
            samples: VecDeque::with_capacity(window + 1),
            count: 0,
            shape: (0..window)
                .map(|n| 0.5 - 0.5 * (TAU * (n as f64 + 0.5) / window as f64).cos())
                .collect(),
            slots: PITCHES_HZ
                .iter()
                .map(|_| Slot {
                    on: false,
                    run: 0,
                    pattern: String::new(),
                    text: String::new(),
                    collecting: None,
                    plain: None,
                    finished_plain: None,
                    floor: 1e-9,
                    peak: 1e-9,
                    last_on: f64::NEG_INFINITY,
                })
                .collect(),
        }
    }

    fn energy(&self, hz: f64) -> f64 {
        let c = 2.0 * (TAU * hz / self.morse.rate).cos();
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        let offset = self.window - self.samples.len();
        for (n, &x) in self.samples.iter().enumerate() {
            let s0 = x as f64 * self.shape[n + offset] + c * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        s1 * s1 + s2 * s2 - c * s1 * s2
    }

    fn hop(&mut self) -> Vec<Heard> {
        let mut heard = Vec::new();
        let hops_per_unit = self.morse.unit() / self.hop as f64;
        let now = self.count as f64 / self.morse.rate;
        for slot in 0..self.slots.len() {
            if Some(slot) == self.own_slot {
                continue;
            }
            let energy = self.energy(PITCHES_HZ[slot]);
            let state = &mut self.slots[slot];
            state.peak = (state.peak * 0.995).max(energy);
            state.floor = if energy < state.floor {
                energy
            } else {
                state.floor * 1.002 + energy * 1e-4
            };
            let threshold =
                state.floor + (state.peak - state.floor) * if state.on { 0.25 } else { 0.4 };
            let on = energy > threshold && state.peak > state.floor * 20.0;
            if on {
                state.last_on = now;
            }
            if on == state.on {
                state.run += 1;
                if !on && state.run as f64 > 10.0 * hops_per_unit && !state.pattern.is_empty() {
                    finish_letter(state);
                    word_gap(state);
                    if let Some(packet) = take_frame(state) {
                        heard.push(Heard {
                            slot,
                            kind: HeardKind::Packet,
                            packet,
                        });
                    }
                    if let Some((text, kind)) = state.finished_plain.take() {
                        heard.push(Heard {
                            slot,
                            kind,
                            packet: text.into_bytes(),
                        });
                    }
                }
                continue;
            }
            let units = state.run as f64 / hops_per_unit;
            if state.on {
                state.pattern.push(if units < 2.0 { '.' } else { '-' });
            } else if units >= 2.0 {
                finish_letter(state);
                if units >= 5.0 {
                    word_gap(state);
                }
            }
            state.on = on;
            state.run = 1;
            if let Some(packet) = take_frame(state) {
                heard.push(Heard {
                    slot,
                    kind: HeardKind::Packet,
                    packet,
                });
            }
            if let Some((text, kind)) = state.finished_plain.take() {
                heard.push(Heard {
                    slot,
                    kind,
                    packet: text.into_bytes(),
                });
            }
        }
        heard
    }
}

fn word_gap(state: &mut Slot) {
    state.text.push(' ');
    if let Some(plain) = &mut state.plain {
        if !plain.is_empty() && !plain.ends_with(' ') {
            plain.push(' ');
        }
    }
}

fn finish_letter(state: &mut Slot) {
    if state.pattern.is_empty() {
        return;
    }
    let c = letter(&state.pattern).unwrap_or('?');
    state.pattern.clear();
    if c == START {
        state.plain = Some(String::new());
        return;
    }
    if c == END {
        if let Some(text) = state.plain.take() {
            state.finished_plain = Some(check_hashes(text.trim()));
        }
        return;
    }
    if let Some(plain) = &mut state.plain {
        plain.push(c);
        if plain.len() > 4000 {
            state.plain = None;
        }
        return;
    }
    match &mut state.collecting {
        Some(chars) => chars.push(c),
        None => {
            state.text.push(c);
            if state.text.ends_with(MARKER) {
                state.collecting = Some(String::new());
                state.text.clear();
            } else if state.text.len() > 64 {
                state.text.drain(..32);
            }
        }
    }
}

fn take_frame(state: &mut Slot) -> Option<Vec<u8>> {
    let chars = state.collecting.as_ref()?;
    let header_chars = chars_for(frame::HEADER_BYTES);
    if chars.len() < header_chars {
        return None;
    }
    let header = from_base32(&chars[..header_chars], frame::HEADER_BYTES);
    let Some(body) = frame::length_after_header(&header) else {
        state.collecting = None;
        return None;
    };
    let total = frame::HEADER_BYTES + body;
    if chars.len() < chars_for(total) {
        return None;
    }
    let bytes = from_base32(&chars[..chars_for(total)], total);
    state.collecting = None;
    frame::decode(&bytes[..frame::HEADER_BYTES], &bytes[frame::HEADER_BYTES..])
}

impl Decoder for MorseDecoder {
    fn name(&self) -> &str {
        "morse"
    }

    fn slots(&self) -> usize {
        PITCHES_HZ.len()
    }

    fn push(&mut self, input: &[f32]) -> Vec<Heard> {
        let mut heard = Vec::new();
        for &x in input {
            if self.samples.len() == self.window {
                self.samples.pop_front();
            }
            self.samples.push_back(x);
            self.count += 1;
            self.since_hop += 1;
            if self.since_hop >= self.hop {
                self.since_hop = 0;
                heard.extend(self.hop());
            }
        }
        heard
    }

    fn busy_slots(&self) -> Vec<bool> {
        let now = self.count as f64 / self.morse.rate;
        self.slots
            .iter()
            .map(|s| s.collecting.is_some() || now - s.last_on < BUSY_SECONDS)
            .collect()
    }

    fn set_own_slot(&mut self, slot: Option<usize>) {
        self.own_slot = slot;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base32_round_trips() {
        let bytes: Vec<u8> = (0..23).map(|i| (i * 37 + 5) as u8).collect();
        assert_eq!(from_base32(&to_base32(&bytes), bytes.len()), bytes);
    }

    #[test]
    fn every_letter_and_digit_has_its_own_code() {
        for (c, pattern) in CODES {
            assert_eq!(letter(pattern), Some(c));
        }
    }
}

#[cfg(test)]
mod plain_tests {
    use super::*;

    #[test]
    fn plain_text_is_keyed_as_standard_morse() {
        assert_eq!(
            keyable("Moro, mitä kuuluu? (ääkköset + kaikki)"),
            "MORO, MITÄ KUULUU? (ÄÄKKÖSET KAIKKI)"
        );
        assert_eq!(code('S'), Some("..."));
        assert_eq!(letter("-.-.-"), Some(START));
        assert_eq!(letter(".-.-."), Some(END));
    }

    #[test]
    fn plain_morse_is_heard_as_text() {
        let rate = 48000.0;
        let morse = Morse::new(25.0, rate);
        let rendered = morse.render_text(2, "cq cq de korso, moro!", 0.5).unwrap();
        let mut air = vec![0.0f32; 24000];
        air.extend(&rendered.samples);
        air.extend(vec![0.0f32; 48000]);
        let mut decoder = morse.decoder(None);
        let heard: Vec<Heard> = air.chunks(256).flat_map(|c| decoder.push(c)).collect();
        assert_eq!(
            heard,
            vec![Heard {
                slot: 2,
                kind: HeardKind::PlainText,
                packet: b"CQ CQ DE KORSO, MORO!".to_vec()
            }]
        );
    }

    #[test]
    fn plain_morse_starts_and_ends_with_a_hash_of_the_text() {
        let hash = text_hash("CQ DE KORSO");
        assert_eq!(hash.len(), 4);
        assert_eq!(
            with_hashes("CQ DE KORSO"),
            format!("{hash} = CQ DE KORSO = {hash}")
        );
        assert_eq!(
            check_hashes(&format!("{hash} = CQ DE KORSO = {hash}")),
            ("CQ DE KORSO".to_string(), HeardKind::PlainText)
        );
        assert_eq!(
            check_hashes(&format!("{hash} = CQ DE KORSA = {hash}")),
            ("CQ DE KORSA".to_string(), HeardKind::GarbledPlainText)
        );
        assert_eq!(
            check_hashes("CQ DE KORSO"),
            ("CQ DE KORSO".to_string(), HeardKind::GarbledPlainText)
        );
    }
}
