use std::collections::{HashMap, HashSet, VecDeque};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::lz;

pub const ID_BYTES: usize = 8;
pub const KEY_BYTES: usize = 32;
pub const SIGNATURE_BYTES: usize = 64;
pub const TAG_BYTES: usize = 16;
pub const MAX_PAYLOAD: usize = 4096;

const WITH_ID: u8 = 0x01;
const WITH_KEY: u8 = 0x02;
const COMPRESSED: u8 = 0x80;
const ENCRYPTED: u8 = 0x40;
const KIND: u8 = 0x3f;
const SIGNED_PREFIX: &[u8] = b"cheet/1";
const PASSPHRASE_PREFIX: &[u8] = b"cheet/shared-key/1\0";
const REMEMBERED_MESSAGES: usize = 8192;
const WAITING_FOR_KEY: usize = 64;

pub type ClientId = [u8; ID_BYTES];

#[derive(Clone)]
pub struct SharedKey([u8; 32]);

impl SharedKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn from_passphrase(passphrase: &str) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(PASSPHRASE_PREFIX);
        hasher.update(passphrase.as_bytes());
        Self(hasher.finalize().into())
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.0
    }

    fn cipher(&self) -> ChaCha20Poly1305 {
        ChaCha20Poly1305::new(Key::from_slice(&self.0))
    }
}

fn nonce(id: &ClientId, seq: u32) -> Nonce {
    let mut bytes = [0u8; 12];
    bytes[..ID_BYTES].copy_from_slice(id);
    bytes[ID_BYTES..].copy_from_slice(&seq.to_be_bytes());
    *Nonce::from_slice(&bytes)
}

pub struct Identity {
    key: SigningKey,
}

impl Identity {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self {
            key: SigningKey::from_bytes(&seed),
        }
    }

    pub fn id(&self) -> ClientId {
        client_id(&self.key.verifying_key())
    }

    pub fn public_key(&self) -> [u8; KEY_BYTES] {
        self.key.verifying_key().to_bytes()
    }

    pub fn seal(
        &self,
        shared: &SharedKey,
        seq: u32,
        payload: &[u8],
        dictionary: &[u8],
        include_key: bool,
    ) -> Vec<u8> {
        self.pack(Some(shared), seq, payload, dictionary, include_key)
    }

    pub fn broadcast(
        &self,
        seq: u32,
        payload: &[u8],
        dictionary: &[u8],
        include_key: bool,
    ) -> Vec<u8> {
        self.pack(None, seq, payload, dictionary, include_key)
    }

    pub fn pack(
        &self,
        shared: Option<&SharedKey>,
        seq: u32,
        payload: &[u8],
        dictionary: &[u8],
        include_key: bool,
    ) -> Vec<u8> {
        assert!(
            payload.len() <= MAX_PAYLOAD,
            "a payload can be at most {MAX_PAYLOAD} bytes"
        );
        let id = self.id();
        let encrypted = if shared.is_some() { ENCRYPTED } else { 0 };
        let signature = self
            .key
            .sign(&signed_bytes(&id, seq, encrypted != 0, payload));
        let packed = lz::compress(payload, dictionary);
        let (body, compressed) = if packed.len() < payload.len() {
            (packed, COMPRESSED)
        } else {
            (payload.to_vec(), 0)
        };
        let mut header = Vec::with_capacity(1 + KEY_BYTES + 4);
        if include_key {
            header.push(WITH_KEY | compressed | encrypted);
            header.extend_from_slice(&self.public_key());
        } else {
            header.push(WITH_ID | compressed | encrypted);
            header.extend_from_slice(&id);
        }
        header.extend_from_slice(&seq.to_be_bytes());
        let mut content = body;
        content.extend_from_slice(&signature.to_bytes());
        let content = match shared {
            Some(shared) => shared
                .cipher()
                .encrypt(
                    &nonce(&id, seq),
                    Payload {
                        msg: &content,
                        aad: &header,
                    },
                )
                .expect("encryption of a bounded message cannot fail"),
            None => content,
        };
        let mut out = header;
        out.extend(content);
        out
    }
}

pub fn client_id(key: &VerifyingKey) -> ClientId {
    let digest = Sha256::digest(key.as_bytes());
    let mut id = [0u8; ID_BYTES];
    id.copy_from_slice(&digest[..ID_BYTES]);
    id
}

fn signed_bytes(id: &ClientId, seq: u32, encrypted: bool, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(SIGNED_PREFIX.len() + ID_BYTES + 5 + payload.len());
    bytes.extend_from_slice(SIGNED_PREFIX);
    bytes.extend_from_slice(id);
    bytes.extend_from_slice(&seq.to_be_bytes());
    bytes.push(u8::from(encrypted));
    bytes.extend_from_slice(payload);
    bytes
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub sender: ClientId,
    pub seq: u32,
    pub encrypted: bool,
    pub payload: Vec<u8>,
    pub packet: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Malformed,
    WrongKey,
    NoKey,
    BadSignature,
    Duplicate,
    WaitingForKey,
}

pub struct Inbox {
    shared: Option<SharedKey>,
    dictionary: Vec<u8>,
    keys: HashMap<ClientId, VerifyingKey>,
    seen: HashSet<(ClientId, u32)>,
    seen_order: VecDeque<(ClientId, u32)>,
    waiting: VecDeque<(ClientId, Vec<u8>)>,
}

struct Parsed<'a> {
    sender: ClientId,
    key: Option<VerifyingKey>,
    seq: u32,
    header: &'a [u8],
    content: &'a [u8],
    compressed: bool,
    encrypted: bool,
}

impl Inbox {
    pub fn new(shared: Option<SharedKey>, dictionary: &[u8]) -> Self {
        Self {
            shared,
            dictionary: dictionary.to_vec(),
            keys: HashMap::new(),
            seen: HashSet::new(),
            seen_order: VecDeque::new(),
            waiting: VecDeque::new(),
        }
    }

    pub fn learn_key(&mut self, key: [u8; KEY_BYTES]) -> Option<ClientId> {
        let key = VerifyingKey::from_bytes(&key).ok()?;
        let id = client_id(&key);
        self.keys.insert(id, key);
        Some(id)
    }

    pub fn mark_seen(&mut self, sender: ClientId, seq: u32) {
        if self.seen.insert((sender, seq)) {
            self.seen_order.push_back((sender, seq));
            if self.seen_order.len() > REMEMBERED_MESSAGES {
                let oldest = self.seen_order.pop_front().expect("not empty");
                self.seen.remove(&oldest);
            }
        }
    }

    pub fn has_seen(&self, sender: &ClientId, seq: u32) -> bool {
        self.seen.contains(&(*sender, seq))
    }

    pub fn open(&mut self, packet: &[u8]) -> Vec<Result<Message, Refused>> {
        let first = self.open_one(packet);
        let learned = first.is_ok() && packet.first().is_some_and(|k| k & KIND == WITH_KEY);
        let mut results = vec![first];
        if learned {
            results.extend(self.release_waiting());
        }
        results
    }

    fn open_one(&mut self, packet: &[u8]) -> Result<Message, Refused> {
        let parsed = parse(packet).ok_or(Refused::Malformed)?;
        if self.has_seen(&parsed.sender, parsed.seq) {
            return Err(Refused::Duplicate);
        }
        let secret = if parsed.encrypted {
            let shared = self.shared.as_ref().ok_or(Refused::NoKey)?;
            shared
                .cipher()
                .decrypt(
                    &nonce(&parsed.sender, parsed.seq),
                    Payload {
                        msg: parsed.content,
                        aad: parsed.header,
                    },
                )
                .map_err(|_| Refused::WrongKey)?
        } else {
            parsed.content.to_vec()
        };
        if secret.len() < SIGNATURE_BYTES {
            return Err(Refused::Malformed);
        }
        let (body, signature) = secret.split_at(secret.len() - SIGNATURE_BYTES);
        let signature =
            Signature::from_bytes(signature.try_into().map_err(|_| Refused::Malformed)?);
        let key = match parsed
            .key
            .or_else(|| self.keys.get(&parsed.sender).copied())
        {
            Some(key) => key,
            None => {
                if self.waiting.len() >= WAITING_FOR_KEY {
                    self.waiting.pop_front();
                }
                self.waiting.push_back((parsed.sender, packet.to_vec()));
                return Err(Refused::WaitingForKey);
            }
        };
        let payload = if parsed.compressed {
            lz::decompress(body, &self.dictionary).ok_or(Refused::Malformed)?
        } else {
            body.to_vec()
        };
        if payload.len() > MAX_PAYLOAD {
            return Err(Refused::Malformed);
        }
        key.verify(
            &signed_bytes(&parsed.sender, parsed.seq, parsed.encrypted, &payload),
            &signature,
        )
        .map_err(|_| Refused::BadSignature)?;
        if parsed.key.is_some() {
            self.keys.insert(parsed.sender, key);
        }
        self.mark_seen(parsed.sender, parsed.seq);
        Ok(Message {
            sender: parsed.sender,
            seq: parsed.seq,
            encrypted: parsed.encrypted,
            payload,
            packet: packet.to_vec(),
        })
    }

    fn release_waiting(&mut self) -> Vec<Result<Message, Refused>> {
        let known: Vec<(ClientId, Vec<u8>)> = self
            .waiting
            .iter()
            .filter(|(id, _)| self.keys.contains_key(id))
            .cloned()
            .collect();
        self.waiting.retain(|(id, _)| !self.keys.contains_key(id));
        known
            .into_iter()
            .map(|(_, packet)| self.open_one(&packet))
            .collect()
    }
}

fn parse(packet: &[u8]) -> Option<Parsed<'_>> {
    let kind = *packet.first()?;
    let compressed = kind & COMPRESSED != 0;
    let encrypted = kind & ENCRYPTED != 0;
    let (sender, key, after) = match kind & KIND {
        WITH_ID => {
            let id: ClientId = packet.get(1..1 + ID_BYTES)?.try_into().ok()?;
            (id, None, 1 + ID_BYTES)
        }
        WITH_KEY => {
            let bytes: [u8; KEY_BYTES] = packet.get(1..1 + KEY_BYTES)?.try_into().ok()?;
            let key = VerifyingKey::from_bytes(&bytes).ok()?;
            (client_id(&key), Some(key), 1 + KEY_BYTES)
        }
        _ => return None,
    };
    let seq = u32::from_be_bytes(packet.get(after..after + 4)?.try_into().ok()?);
    let header_length = after + 4;
    let tag = if encrypted { TAG_BYTES } else { 0 };
    if packet.len() < header_length + SIGNATURE_BYTES + tag {
        return None;
    }
    Some(Parsed {
        sender,
        key,
        seq,
        header: &packet[..header_length],
        content: &packet[header_length..],
        compressed,
        encrypted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> SharedKey {
        SharedKey::from_passphrase("steissin pubi")
    }

    fn someone(n: u8) -> Identity {
        Identity::from_seed([n; 32])
    }

    #[test]
    fn a_sealed_message_opens_once_and_then_counts_as_a_duplicate() {
        let alice = someone(1);
        let mut inbox = Inbox::new(Some(shared()), b"");
        let packet = alice.seal(&shared(), 7, b"moro", b"", true);
        let first = inbox.open(&packet);
        assert_eq!(first[0].as_ref().unwrap().payload, b"moro");
        assert_eq!(first[0].as_ref().unwrap().sender, alice.id());
        assert_eq!(inbox.open(&packet)[0], Err(Refused::Duplicate));
    }

    #[test]
    fn a_changed_byte_breaks_the_signature() {
        let alice = someone(1);
        let mut packet = alice.seal(&shared(), 1, b"tuoppi 650", b"", true);
        let at = 1 + KEY_BYTES + 4 + 3;
        packet[at] ^= 1;
        assert_eq!(
            Inbox::new(Some(shared()), b"").open(&packet)[0],
            Err(Refused::WrongKey)
        );
    }

    #[test]
    fn someone_else_cannot_send_with_my_id() {
        let alice = someone(1);
        let mallory = someone(2);
        let mut inbox = Inbox::new(Some(shared()), b"");
        inbox.open(&alice.seal(&shared(), 1, b"hei", b"", true));
        let forged = forge_as(&alice, &mallory, 2, b"alice says hi");
        assert_eq!(inbox.open(&forged)[0], Err(Refused::BadSignature));
    }

    #[test]
    fn a_message_without_the_key_waits_until_the_key_arrives() {
        let alice = someone(1);
        let mut inbox = Inbox::new(Some(shared()), b"");
        let short = alice.seal(&shared(), 2, b"toka", b"", false);
        assert_eq!(inbox.open(&short)[0], Err(Refused::WaitingForKey));
        let results = inbox.open(&alice.seal(&shared(), 1, b"eka", b"", true));
        let payloads: Vec<Vec<u8>> = results.into_iter().map(|r| r.unwrap().payload).collect();
        assert_eq!(payloads, vec![b"eka".to_vec(), b"toka".to_vec()]);
    }

    #[test]
    fn a_shared_dictionary_shrinks_the_packet() {
        let alice = someone(1);
        let dictionary = "PAA steissin_piikki (asukas_id, selite, muutos_sentteinä)\nNÄÄ VITUN ("
            .as_bytes()
            .to_vec();
        let text = "PAA steissin_piikki (asukas_id, selite, muutos_sentteinä)\nNÄÄ VITUN (40, 'Talon tuoppi', 650);";
        let small = alice.seal(&shared(), 1, text.as_bytes(), &dictionary, false);
        let plain = alice.seal(&shared(), 1, text.as_bytes(), b"", false);
        assert!(
            small.len() + 50 < plain.len(),
            "{} vs {}",
            small.len(),
            plain.len()
        );
        assert_eq!(
            Inbox::new(Some(shared()), &dictionary).open(&alice.seal(
                &shared(),
                1,
                text.as_bytes(),
                &dictionary,
                true
            ))[0]
                .as_ref()
                .unwrap()
                .payload,
            text.as_bytes()
        );
    }

    #[test]
    fn garbage_is_malformed_not_a_panic() {
        let mut inbox = Inbox::new(Some(shared()), b"x");
        for n in 0..500u32 {
            let bytes: Vec<u8> = (0..n % 140)
                .map(|i| (n.wrapping_mul(2246822519).wrapping_add(i * 13) >> 9) as u8)
                .collect();
            let _ = inbox.open(&bytes);
        }
    }

    fn forge_as(victim: &Identity, forger: &Identity, seq: u32, payload: &[u8]) -> Vec<u8> {
        let id = victim.id();
        let signature = forger.key.sign(&signed_bytes(&id, seq, true, payload));
        let mut header = vec![WITH_ID | ENCRYPTED];
        header.extend_from_slice(&id);
        header.extend_from_slice(&seq.to_be_bytes());
        let mut secret = payload.to_vec();
        secret.extend_from_slice(&signature.to_bytes());
        let sealed = shared()
            .cipher()
            .encrypt(
                &nonce(&id, seq),
                Payload {
                    msg: &secret,
                    aad: &header,
                },
            )
            .unwrap();
        header.extend(sealed);
        header
    }

    #[test]
    fn the_wrong_shared_key_cannot_read_or_inject() {
        let alice = someone(1);
        let packet = alice.seal(&shared(), 1, b"salainen", b"", true);
        assert_eq!(
            Inbox::new(Some(SharedKey::from_passphrase("väärä")), b"").open(&packet)[0],
            Err(Refused::WrongKey)
        );
        assert!(!packet.windows(8).any(|w| w == b"salainen"));
    }

    #[test]
    fn a_changed_sender_number_is_refused() {
        let alice = someone(1);
        let mut packet = alice.seal(&shared(), 5, b"tuoppi", b"", true);
        packet[1 + KEY_BYTES + 3] ^= 1;
        assert_eq!(
            Inbox::new(Some(shared()), b"").open(&packet)[0],
            Err(Refused::WrongKey)
        );
    }

    #[test]
    fn an_open_broadcast_is_heard_by_anyone_and_still_signed() {
        let alice = someone(1);
        let packet = alice.broadcast(3, b"kaikki kuulee", b"", true);
        let heard = Inbox::new(None, b"").open(&packet).remove(0).unwrap();
        assert_eq!(
            (heard.payload.as_slice(), heard.encrypted),
            (&b"kaikki kuulee"[..], false)
        );
        let with_key = Inbox::new(Some(shared()), b"")
            .open(&packet)
            .remove(0)
            .unwrap();
        assert_eq!(with_key.payload, b"kaikki kuulee");
        let mut changed = packet.clone();
        let at = 1 + KEY_BYTES + 4 + 2;
        changed[at] ^= 1;
        assert_eq!(
            Inbox::new(None, b"").open(&changed)[0],
            Err(Refused::BadSignature)
        );
    }

    #[test]
    fn an_encrypted_message_needs_a_key() {
        let packet = someone(1).seal(&shared(), 1, b"salainen", b"", true);
        assert_eq!(Inbox::new(None, b"").open(&packet)[0], Err(Refused::NoKey));
    }

    #[test]
    fn an_open_broadcast_is_shorter_by_the_tag() {
        let alice = someone(1);
        assert_eq!(
            alice.seal(&shared(), 1, b"x", b"", false).len(),
            alice.broadcast(1, b"x", b"", false).len() + TAG_BYTES
        );
    }
}
