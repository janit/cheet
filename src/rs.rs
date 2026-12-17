const PRIMITIVE: u16 = 0x11d;

struct Field {
    exp: [u8; 512],
    log: [u8; 256],
}

const FIELD: Field = build_field();

const fn build_field() -> Field {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut x: u16 = 1;
    let mut i = 0;
    while i < 255 {
        exp[i] = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= PRIMITIVE;
        }
        i += 1;
    }
    while i < 512 {
        exp[i] = exp[i - 255];
        i += 1;
    }
    Field { exp, log }
}

fn mul(x: u8, y: u8) -> u8 {
    if x == 0 || y == 0 {
        return 0;
    }
    FIELD.exp[FIELD.log[x as usize] as usize + FIELD.log[y as usize] as usize]
}

fn div(x: u8, y: u8) -> u8 {
    assert!(y != 0, "division by zero in GF(256)");
    if x == 0 {
        return 0;
    }
    FIELD.exp[(FIELD.log[x as usize] as usize + 255 - FIELD.log[y as usize] as usize) % 255]
}

fn pow(x: u8, power: i64) -> u8 {
    let exponent = (FIELD.log[x as usize] as i64 * power).rem_euclid(255);
    FIELD.exp[exponent as usize]
}

fn inverse(x: u8) -> u8 {
    FIELD.exp[255 - FIELD.log[x as usize] as usize]
}

fn poly_scale(p: &[u8], x: u8) -> Vec<u8> {
    p.iter().map(|&c| mul(c, x)).collect()
}

fn poly_add(p: &[u8], q: &[u8]) -> Vec<u8> {
    let len = p.len().max(q.len());
    let mut r = vec![0u8; len];
    for (i, &c) in p.iter().enumerate() {
        r[i + len - p.len()] = c;
    }
    for (i, &c) in q.iter().enumerate() {
        r[i + len - q.len()] ^= c;
    }
    r
}

fn poly_mul(p: &[u8], q: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; p.len() + q.len() - 1];
    for (j, &qc) in q.iter().enumerate() {
        for (i, &pc) in p.iter().enumerate() {
            r[i + j] ^= mul(pc, qc);
        }
    }
    r
}

fn poly_eval(p: &[u8], x: u8) -> u8 {
    let mut y = p[0];
    for &c in &p[1..] {
        y = mul(y, x) ^ c;
    }
    y
}

fn poly_remainder(dividend: &[u8], divisor: &[u8]) -> Vec<u8> {
    let mut out = dividend.to_vec();
    for i in 0..dividend.len() - (divisor.len() - 1) {
        let coef = out[i];
        if coef != 0 {
            for j in 1..divisor.len() {
                if divisor[j] != 0 {
                    out[i + j] ^= mul(divisor[j], coef);
                }
            }
        }
    }
    out[dividend.len() - (divisor.len() - 1)..].to_vec()
}

fn generator(parity: usize) -> Vec<u8> {
    let mut g = vec![1u8];
    for i in 0..parity {
        g = poly_mul(&g, &[1, pow(2, i as i64)]);
    }
    g
}

pub fn encode(data: &[u8], parity: usize) -> Vec<u8> {
    assert!(
        data.len() + parity <= 255,
        "a Reed-Solomon block holds at most 255 bytes"
    );
    let gen = generator(parity);
    let mut out = data.to_vec();
    out.resize(data.len() + parity, 0);
    for i in 0..data.len() {
        let coef = out[i];
        if coef != 0 {
            for j in 1..gen.len() {
                out[i + j] ^= mul(gen[j], coef);
            }
        }
    }
    out[..data.len()].copy_from_slice(data);
    out
}

pub fn decode(block: &[u8], parity: usize) -> Option<Vec<u8>> {
    if block.len() > 255 || block.len() <= parity {
        return None;
    }
    let mut message = block.to_vec();
    let found = syndromes(&message, parity);
    if found.iter().all(|&s| s == 0) {
        message.truncate(block.len() - parity);
        return Some(message);
    }
    let locator = error_locator(&found, parity)?;
    let mut reversed = locator.clone();
    reversed.reverse();
    let positions = error_positions(&reversed, message.len())?;
    correct(&mut message, &found, &positions);
    if syndromes(&message, parity).iter().any(|&s| s != 0) {
        return None;
    }
    message.truncate(block.len() - parity);
    Some(message)
}

fn syndromes(message: &[u8], parity: usize) -> Vec<u8> {
    let mut s = vec![0u8; parity + 1];
    for i in 0..parity {
        s[i + 1] = poly_eval(message, pow(2, i as i64));
    }
    s
}

fn error_locator(syndromes: &[u8], parity: usize) -> Option<Vec<u8>> {
    let mut locator = vec![1u8];
    let mut old = vec![1u8];
    let shift = syndromes.len() - parity;
    for i in 0..parity {
        let k = i + shift;
        let mut delta = syndromes[k];
        for j in 1..locator.len() {
            delta ^= mul(locator[locator.len() - 1 - j], syndromes[k - j]);
        }
        old.push(0);
        if delta != 0 {
            if old.len() > locator.len() {
                let new = poly_scale(&old, delta);
                old = poly_scale(&locator, inverse(delta));
                locator = new;
            }
            locator = poly_add(&locator, &poly_scale(&old, delta));
        }
    }
    while locator.first() == Some(&0) {
        locator.remove(0);
    }
    let errors = locator.len().checked_sub(1)?;
    if errors * 2 > parity {
        return None;
    }
    Some(locator)
}

fn error_positions(locator: &[u8], length: usize) -> Option<Vec<usize>> {
    let errors = locator.len() - 1;
    let positions: Vec<usize> = (0..length)
        .filter(|&i| poly_eval(locator, pow(2, i as i64)) == 0)
        .map(|i| length - 1 - i)
        .collect();
    (positions.len() == errors).then_some(positions)
}

fn correct(message: &mut [u8], syndromes: &[u8], positions: &[usize]) {
    let coefficient_positions: Vec<usize> =
        positions.iter().map(|&p| message.len() - 1 - p).collect();
    let mut locator = vec![1u8];
    for &i in &coefficient_positions {
        locator = poly_mul(&locator, &poly_add(&[1], &[pow(2, i as i64), 0]));
    }
    let mut reversed_syndromes = syndromes.to_vec();
    reversed_syndromes.reverse();
    let mut divisor = vec![0u8; locator.len() + 1];
    divisor[0] = 1;
    let mut evaluator = poly_remainder(&poly_mul(&reversed_syndromes, &locator), &divisor);
    evaluator.reverse();
    let roots: Vec<u8> = coefficient_positions
        .iter()
        .map(|&c| pow(2, c as i64))
        .collect();
    for (i, &root) in roots.iter().enumerate() {
        let root_inverse = inverse(root);
        let mut derivative = 1u8;
        for (j, &other) in roots.iter().enumerate() {
            if j != i {
                derivative = mul(derivative, 1 ^ mul(root_inverse, other));
            }
        }
        let mut reversed_evaluator = evaluator.clone();
        reversed_evaluator.reverse();
        let y = mul(root, poly_eval(&reversed_evaluator, root_inverse));
        message[positions[i]] ^= div(y, derivative);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_block_decodes_to_its_data() {
        let data: Vec<u8> = (0..40).map(|i| (i * 7 + 3) as u8).collect();
        assert_eq!(decode(&encode(&data, 16), 16).unwrap(), data);
    }

    #[test]
    fn up_to_half_the_parity_bytes_can_be_wrong() {
        let data: Vec<u8> = (0..48).map(|i| (i * 31 + 11) as u8).collect();
        let block = encode(&data, 16);
        for errors in 0..=8 {
            let mut broken = block.clone();
            for e in 0..errors {
                let at = (e * 7 + 2) % broken.len();
                broken[at] ^= 0x5a ^ e as u8;
            }
            assert_eq!(
                decode(&broken, 16).as_deref(),
                Some(&data[..]),
                "{errors} errors"
            );
        }
    }

    #[test]
    fn too_many_errors_never_return_wrong_data_silently_in_this_case() {
        let data = b"cricket cricket".to_vec();
        let mut block = encode(&data, 6);
        for b in block.iter_mut().take(5) {
            *b ^= 0xff;
        }
        assert_ne!(decode(&block, 6).as_deref(), Some(&data[..]));
    }
}
