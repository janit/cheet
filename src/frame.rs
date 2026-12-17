use crate::{crc, rs};

pub const HEADER_DATA: usize = 2;
pub const HEADER_PARITY: usize = 6;
pub const HEADER_BYTES: usize = HEADER_DATA + HEADER_PARITY;
pub const BLOCK_DATA: usize = 48;
pub const BLOCK_PARITY: usize = 16;
pub const MAX_FRAME: usize = 4096 + 256;

pub fn encode(packet: &[u8]) -> Vec<u8> {
    assert!(
        packet.len() <= MAX_FRAME,
        "a frame can carry at most {MAX_FRAME} bytes"
    );
    let mut data = packet.to_vec();
    data.extend_from_slice(&crc::crc32(packet).to_be_bytes());
    let mut out = rs::encode(&(data.len() as u16).to_be_bytes(), HEADER_PARITY);
    for chunk in data.chunks(BLOCK_DATA) {
        out.extend(rs::encode(chunk, BLOCK_PARITY));
    }
    out
}

pub fn length_after_header(header: &[u8]) -> Option<usize> {
    let decoded = rs::decode(header, HEADER_PARITY)?;
    let data = u16::from_be_bytes([decoded[0], decoded[1]]) as usize;
    if !(4..=MAX_FRAME + 4).contains(&data) {
        return None;
    }
    let blocks = data.div_ceil(BLOCK_DATA);
    Some(data + blocks * BLOCK_PARITY)
}

pub fn decode(header: &[u8], body: &[u8]) -> Option<Vec<u8>> {
    let decoded = rs::decode(header, HEADER_PARITY)?;
    let length = u16::from_be_bytes([decoded[0], decoded[1]]) as usize;
    let mut data = Vec::with_capacity(length);
    let mut rest = body;
    while data.len() < length {
        let chunk = (length - data.len()).min(BLOCK_DATA);
        let block = rest.get(..chunk + BLOCK_PARITY)?;
        data.extend(rs::decode(block, BLOCK_PARITY)?);
        rest = &rest[chunk + BLOCK_PARITY..];
    }
    let (packet, check) = data.split_at(length - 4);
    (crc::crc32(packet).to_be_bytes() == check).then(|| packet.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_repairs_errors() {
        let packet: Vec<u8> = (0..130).map(|i| (i * 13) as u8).collect();
        let mut bytes = encode(&packet);
        assert_eq!(
            length_after_header(&bytes[..HEADER_BYTES]),
            Some(bytes.len() - HEADER_BYTES)
        );
        bytes[1] ^= 0x40;
        bytes[20] ^= 0xff;
        bytes[100] ^= 0x01;
        let (header, body) = bytes.split_at(HEADER_BYTES);
        assert_eq!(decode(header, body), Some(packet));
    }
}
