use std::f64::consts::PI;

const CONSTRAINT: usize = 7;
const STATES: usize = 1 << (CONSTRAINT - 1);
const TAIL: usize = CONSTRAINT - 1;
const GENERATORS: [u32; 2] = [0o133, 0o171];

pub fn bytes_to_bits(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .flat_map(|&b| (0..8).rev().map(move |i| (b >> i) & 1))
        .collect()
}

pub fn bits_to_bytes(bits: &[u8]) -> Vec<u8> {
    bits.chunks(8)
        .map(|chunk| chunk.iter().fold(0u8, |acc, &bit| (acc << 1) | bit))
        .collect()
}

fn parity(x: u32) -> u8 {
    (x.count_ones() & 1) as u8
}

pub fn encode(data_bits: &[u8]) -> Vec<u8> {
    let mut register = 0u32;
    let mut out = Vec::with_capacity((data_bits.len() + TAIL) * 2);
    for &bit in data_bits.iter().chain(std::iter::repeat_n(&0u8, TAIL)) {
        register = ((register << 1) | bit as u32) & ((1 << CONSTRAINT) - 1);
        for g in GENERATORS {
            out.push(parity(register & g));
        }
    }
    out
}

pub fn decode(soft: &[f32], data_bits: usize) -> Vec<u8> {
    let steps = data_bits + TAIL;
    assert!(
        soft.len() >= steps * 2,
        "not enough soft bits for {data_bits} data bits"
    );
    let mut metric = vec![f32::NEG_INFINITY; STATES];
    metric[0] = 0.0;
    let mut history: Vec<[u8; STATES]> = Vec::with_capacity(steps);
    for step in 0..steps {
        let (a, b) = (soft[step * 2], soft[step * 2 + 1]);
        let mut next = vec![f32::NEG_INFINITY; STATES];
        let mut chosen = [0u8; STATES];
        for (state, &current) in metric.iter().enumerate() {
            if current == f32::NEG_INFINITY {
                continue;
            }
            for bit in 0..2u32 {
                if step >= data_bits && bit == 1 {
                    continue;
                }
                let register = ((state as u32) << 1) | bit;
                let expected = [
                    parity(register & GENERATORS[0]),
                    parity(register & GENERATORS[1]),
                ];
                let gain =
                    if expected[0] == 0 { a } else { -a } + if expected[1] == 0 { b } else { -b };
                let target = (register as usize) & (STATES - 1);
                let candidate = current + gain;
                if candidate > next[target] {
                    next[target] = candidate;
                    chosen[target] = (state >> (CONSTRAINT - 2)) as u8;
                }
            }
        }
        metric = next;
        history.push(chosen);
    }
    let mut state = 0usize;
    let mut bits = vec![0u8; steps];
    for step in (0..steps).rev() {
        bits[step] = (state & 1) as u8;
        let dropped = history[step][state] as usize;
        state = (state >> 1) | (dropped << (CONSTRAINT - 2));
    }
    bits.truncate(data_bits);
    bits
}

pub fn coded_bits(data_bytes: usize) -> usize {
    (data_bytes * 8 + TAIL) * 2
}

pub fn symbols_for(data_bytes: usize, carriers: usize) -> usize {
    coded_bits(data_bytes).div_ceil(carriers * 2)
}

fn place(position: usize, carriers: usize) -> (usize, usize) {
    let p = position % (carriers * 2);
    ((p * 3) % carriers, p / carriers)
}

pub fn to_symbols(coded: &[u8], carriers: usize) -> Vec<Vec<usize>> {
    let symbols = coded.len().div_ceil(carriers * 2);
    let mut out = vec![vec![0usize; carriers]; symbols];
    for (j, &bit) in coded.iter().enumerate() {
        let (carrier, which) = place(j, carriers);
        out[j / (carriers * 2)][carrier] |= (bit as usize) << which;
    }
    out
}

pub fn phase_step(bits: usize) -> f64 {
    match bits & 3 {
        0b00 => PI / 4.0,
        0b01 => 3.0 * PI / 4.0,
        0b11 => 5.0 * PI / 4.0,
        _ => 7.0 * PI / 4.0,
    }
}

pub fn soft_bits(changes: &[Vec<(f64, f64)>], carriers: usize, wanted: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; wanted];
    for (j, value) in out.iter_mut().enumerate() {
        let symbol = j / (carriers * 2);
        let Some(row) = changes.get(symbol) else {
            break;
        };
        let (carrier, which) = place(j, carriers);
        let (re, im) = row[carrier];
        let strength = (re * re + im * im).sqrt().sqrt().max(1e-12);
        *value = (if which == 0 { re } else { im } / strength) as f32;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(seed: u32, n: usize) -> Vec<u8> {
        (0..n)
            .map(|i| {
                ((seed.wrapping_mul(2654435761).wrapping_add(i as u32 * 40503) >> 13) & 1) as u8
            })
            .collect()
    }

    #[test]
    fn clean_soft_bits_decode_back() {
        let data = bits(1, 200);
        let soft: Vec<f32> = encode(&data)
            .iter()
            .map(|&b| if b == 0 { 1.0 } else { -1.0 })
            .collect();
        assert_eq!(decode(&soft, data.len()), data);
    }

    #[test]
    fn scattered_wrong_and_weak_bits_are_corrected() {
        let data = bits(7, 300);
        let mut soft: Vec<f32> = encode(&data)
            .iter()
            .map(|&b| if b == 0 { 1.0 } else { -1.0 })
            .collect();
        for i in (5..soft.len()).step_by(13) {
            soft[i] = -soft[i] * 0.6;
        }
        for i in (9..soft.len()).step_by(7) {
            soft[i] *= 0.05;
        }
        assert_eq!(decode(&soft, data.len()), data);
    }

    #[test]
    fn every_coded_bit_has_its_own_place_in_a_symbol() {
        for carriers in [4, 8, 16] {
            let mut seen = std::collections::HashSet::new();
            for p in 0..carriers * 2 {
                assert!(seen.insert(place(p, carriers)));
            }
        }
    }

    #[test]
    fn symbols_carry_the_coded_bits_through_phase_changes() {
        let data = bits(3, 64);
        let coded = encode(&data);
        let carriers = 8;
        let changes: Vec<Vec<(f64, f64)>> = to_symbols(&coded, carriers)
            .iter()
            .map(|row| {
                row.iter()
                    .map(|&b| (phase_step(b).cos(), phase_step(b).sin()))
                    .collect()
            })
            .collect();
        let soft = soft_bits(&changes, carriers, coded.len());
        assert_eq!(decode(&soft, data.len()), data);
    }
}
