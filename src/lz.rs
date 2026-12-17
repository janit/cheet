const OFFSET_BITS: u32 = 12;
const LENGTH_BITS: u32 = 4;
const MIN_MATCH: usize = 3;
const SHORT_LENGTHS: usize = (1 << LENGTH_BITS) - 1;
const MAX_MATCH: usize = MIN_MATCH + SHORT_LENGTHS + 255;
const WINDOW: usize = 1 << OFFSET_BITS;
const MAX_LENGTH: usize = 65535;

pub fn compress(data: &[u8], dictionary: &[u8]) -> Vec<u8> {
    assert!(
        data.len() <= MAX_LENGTH,
        "a message can be at most {MAX_LENGTH} bytes"
    );
    let dictionary = &dictionary[dictionary.len().saturating_sub(WINDOW - 1)..];
    let mut all = dictionary.to_vec();
    all.extend_from_slice(data);
    let mut out = BitWriter::default();
    out.bits(data.len() as u32, 16);
    let mut at = dictionary.len();
    while at < all.len() {
        let (distance, length) = longest_match(&all, at);
        if length >= MIN_MATCH {
            out.bits(1, 1);
            out.bits((distance - 1) as u32, OFFSET_BITS);
            let extra = length - MIN_MATCH;
            if extra < SHORT_LENGTHS {
                out.bits(extra as u32, LENGTH_BITS);
            } else {
                out.bits(SHORT_LENGTHS as u32, LENGTH_BITS);
                out.bits((extra - SHORT_LENGTHS) as u32, 8);
            }
            at += length;
        } else {
            out.bits(0, 1);
            out.bits(all[at] as u32, 8);
            at += 1;
        }
    }
    out.finish()
}

pub fn decompress(packed: &[u8], dictionary: &[u8]) -> Option<Vec<u8>> {
    let dictionary = &dictionary[dictionary.len().saturating_sub(WINDOW - 1)..];
    let mut input = BitReader::new(packed);
    let length = input.bits(16)? as usize;
    let mut all = dictionary.to_vec();
    let end = dictionary.len() + length;
    while all.len() < end {
        if input.bits(1)? == 1 {
            let distance = input.bits(OFFSET_BITS)? as usize + 1;
            let short = input.bits(LENGTH_BITS)? as usize;
            let run = MIN_MATCH
                + if short == SHORT_LENGTHS {
                    SHORT_LENGTHS + input.bits(8)? as usize
                } else {
                    short
                };
            if distance > all.len() || all.len() + run > end {
                return None;
            }
            let start = all.len() - distance;
            for i in 0..run {
                all.push(all[start + i]);
            }
        } else {
            all.push(input.bits(8)? as u8);
        }
    }
    Some(all.split_off(dictionary.len()))
}

fn longest_match(all: &[u8], at: usize) -> (usize, usize) {
    let mut best = (0, 0);
    let earliest = at.saturating_sub(WINDOW - 1);
    for start in earliest..at {
        let mut length = 0;
        while length < MAX_MATCH
            && at + length < all.len()
            && all[start + length] == all[at + length]
        {
            length += 1;
        }
        if length > best.1 {
            best = (at - start, length);
        }
    }
    best
}

#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    used: u32,
}

impl BitWriter {
    fn bits(&mut self, value: u32, count: u32) {
        for i in (0..count).rev() {
            if self.used == 0 {
                self.bytes.push(0);
            }
            let bit = ((value >> i) & 1) as u8;
            let last = self.bytes.len() - 1;
            self.bytes[last] |= bit << (7 - self.used);
            self.used = (self.used + 1) % 8;
        }
    }

    fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

struct BitReader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn bits(&mut self, count: u32) -> Option<u32> {
        let mut value = 0u32;
        for _ in 0..count {
            let byte = *self.bytes.get(self.position / 8)?;
            let bit = (byte >> (7 - self.position % 8)) & 1;
            value = (value << 1) | bit as u32;
            self.position += 1;
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_with_and_without_a_dictionary() {
        let dictionary = b"PAA steissin_piikki (asukas_id, selite, muutos_sentteina)\nNAA VITUN (";
        for text in [&b""[..], b"a", b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", b"PAA steissin_piikki (asukas_id, selite, muutos_sentteina)\nNAA VITUN (40, 'Talon tuoppi', 650);"] {
            assert_eq!(decompress(&compress(text, dictionary), dictionary).unwrap(), text);
            assert_eq!(decompress(&compress(text, b""), b"").unwrap(), text);
        }
    }

    #[test]
    fn a_dictionary_makes_familiar_text_small() {
        let dictionary = b"PAA steissin_piikki (asukas_id, selite, muutos_sentteina)\nNAA VITUN (";
        let text = b"PAA steissin_piikki (asukas_id, selite, muutos_sentteina)\nNAA VITUN (40, 'Talon tuoppi', 650);";
        assert!(
            compress(text, dictionary).len() * 2 < text.len(),
            "{}",
            compress(text, dictionary).len()
        );
    }

    #[test]
    fn garbage_never_panics() {
        for seed in 0..2000u32 {
            let bytes: Vec<u8> = (0..(seed % 40))
                .map(|i| (seed.wrapping_mul(2654435761).wrapping_add(i * 97) >> 7) as u8)
                .collect();
            let _ = decompress(&bytes, b"abc");
        }
    }
}
