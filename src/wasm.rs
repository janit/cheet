use std::cell::RefCell;

use crate::band::BandPlan;
use crate::modem::{Listener, Speaker, Voice};
use crate::morse::Morse;
use crate::packet::{Identity, Inbox, Refused, SharedKey, KEY_BYTES};
use crate::port::{Decoder, Encoder, Heard, HeardKind};

struct Modem {
    speaker: Speaker,
    listener: Listener,
    heard: Vec<Heard>,
}

thread_local! {
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static MODEMS: RefCell<Vec<Option<Modem>>> = const { RefCell::new(Vec::new()) };
    static IDENTITIES: RefCell<Vec<Option<Identity>>> = const { RefCell::new(Vec::new()) };
    static INBOXES: RefCell<Vec<Option<Inbox>>> = const { RefCell::new(Vec::new()) };
}

fn bytes<'a>(pointer: *const u8, length: usize) -> &'a [u8] {
    if length == 0 {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(pointer, length) }
}

fn floats<'a>(pointer: *mut f32, length: usize) -> &'a mut [f32] {
    unsafe { std::slice::from_raw_parts_mut(pointer, length) }
}

fn set_result(value: Vec<u8>) -> usize {
    RESULT.with(|r| {
        *r.borrow_mut() = value;
        r.borrow().len()
    })
}

fn store<T>(table: &'static std::thread::LocalKey<RefCell<Vec<Option<T>>>>, value: T) -> u32 {
    table.with(|t| {
        let mut t = t.borrow_mut();
        t.push(Some(value));
        t.len() as u32
    })
}

fn with<T, R>(
    table: &'static std::thread::LocalKey<RefCell<Vec<Option<T>>>>,
    handle: u32,
    f: impl FnOnce(&mut T) -> R,
) -> R {
    table.with(|t| {
        let mut t = t.borrow_mut();
        let item = t
            .get_mut(handle as usize - 1)
            .and_then(Option::as_mut)
            .expect("handle refers to a live object");
        f(item)
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn voice(code: u32) -> Voice {
    match code {
        1 => Voice::Bird,
        2 => Voice::Wave,
        3 => Voice::Bass,
        4 => Voice::Drums,
        5 => Voice::Didgeridoo,
        6 => Voice::Metal,
        7 => Voice::Morse,
        8 => Voice::GFunk,
        9 => Voice::Vocalese,
        10 => Voice::Ultrasonic,
        11 => Voice::Crickets,
        _ => Voice::Tones,
    }
}

#[derive(Clone, Copy)]
struct Choice {
    code: u32,
    low_hz: f64,
    high_hz: f64,
    tones: u32,
    guard: u32,
    wpm: f64,
}

impl Choice {
    fn plan(&self) -> Result<BandPlan, String> {
        let v = voice(self.code);
        if v == Voice::Morse || v.instrument().is_some() {
            return Ok(v.default_plan());
        }
        if v == Voice::Bass {
            return BandPlan::bass(
                self.low_hz,
                self.high_hz,
                self.tones as usize,
                self.guard as usize,
            );
        }
        BandPlan::new(
            self.low_hz,
            self.high_hz,
            self.tones as usize,
            self.guard as usize,
        )
    }

    fn encoder(&self, rate: f64) -> Result<Box<dyn Encoder>, String> {
        let v = voice(self.code);
        if v == Voice::Morse {
            return Ok(Morse::new(self.wpm, rate).encoder());
        }
        Ok(v.encoder(rate, self.plan()?))
    }

    fn decoder(&self, rate: f64, own_slot: Option<usize>) -> Result<Box<dyn Decoder>, String> {
        let v = voice(self.code);
        if v == Voice::Morse {
            return Ok(Morse::new(self.wpm, rate).decoder(own_slot));
        }
        Ok(v.decoder(rate, self.plan()?, own_slot))
    }
}

#[no_mangle]
pub extern "C" fn cricket_alloc(size: usize) -> *mut u8 {
    let mut buffer = Vec::<u8>::with_capacity(size.max(1));
    let pointer = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    pointer
}

#[no_mangle]
pub extern "C" fn cricket_free(pointer: *mut u8, size: usize) {
    unsafe { drop(Vec::from_raw_parts(pointer, 0, size.max(1))) }
}

#[no_mangle]
pub extern "C" fn cricket_result() -> *const u8 {
    RESULT.with(|r| r.borrow().as_ptr())
}

#[no_mangle]
pub extern "C" fn cricket_plan(
    voice_code: u32,
    low_hz: f64,
    high_hz: f64,
    tones: u32,
    guard: u32,
    wpm: f64,
) -> usize {
    let choice = Choice {
        code: voice_code,
        low_hz,
        high_hz,
        tones,
        guard,
        wpm,
    };
    let text = match choice.encoder(48000.0) {
        Ok(encoder) => {
            let slots: Vec<String> = (0..encoder.slots())
                .map(|s| {
                    let (low, high) = encoder.band(s);
                    format!("[{low:.1},{high:.1}]")
                })
                .collect();
            format!(
                "{{\"ok\":true,\"voice\":{:?},\"slots\":[{}]}}",
                encoder.name(),
                slots.join(",")
            )
        }
        Err(message) => format!("{{\"ok\":false,\"error\":{message:?}}}"),
    };
    set_result(text.into_bytes())
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn cricket_modem_new(
    voice_code: u32,
    sample_rate: f64,
    low_hz: f64,
    high_hz: f64,
    tones: u32,
    guard: u32,
    wpm: f64,
    slot: u32,
) -> u32 {
    let choice = Choice {
        code: voice_code,
        low_hz,
        high_hz,
        tones,
        guard,
        wpm,
    };
    let Ok(encoder) = choice.encoder(sample_rate) else {
        return 0;
    };
    let slot = (slot as usize).min(encoder.slots() - 1);
    let own_slot = (encoder.slots() > 1).then_some(slot);
    let Ok(decoder) = choice.decoder(sample_rate, own_slot) else {
        return 0;
    };
    store(
        &MODEMS,
        Modem {
            speaker: Speaker::with_encoder(encoder, slot),
            listener: Listener::with_decoder(decoder),
            heard: Vec::new(),
        },
    )
}

#[no_mangle]
pub extern "C" fn cricket_modem_set_slot(handle: u32, slot: u32) {
    with(&MODEMS, handle, |m| {
        m.speaker.set_slot(slot as usize);
        if m.speaker.slots() > 1 {
            m.listener.set_own_slot(Some(slot as usize));
        }
    })
}

#[no_mangle]
pub extern "C" fn cricket_modem_set_volume(handle: u32, volume: f32) {
    with(&MODEMS, handle, |m| m.speaker.set_volume(volume))
}

#[no_mangle]
pub extern "C" fn cricket_modem_send(handle: u32, pointer: *const u8, length: usize) {
    let packet = bytes(pointer, length).to_vec();
    with(&MODEMS, handle, |m| m.speaker.send(&packet))
}

#[no_mangle]
pub extern "C" fn cricket_modem_send_text(handle: u32, pointer: *const u8, length: usize) -> u32 {
    let text = String::from_utf8_lossy(bytes(pointer, length)).into_owned();
    with(&MODEMS, handle, |m| u32::from(m.speaker.send_text(&text)))
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn cricket_seconds_for_text(
    voice_code: u32,
    low_hz: f64,
    high_hz: f64,
    tones: u32,
    guard: u32,
    wpm: f64,
    pointer: *const u8,
    length: usize,
) -> f64 {
    let choice = Choice {
        code: voice_code,
        low_hz,
        high_hz,
        tones,
        guard,
        wpm,
    };
    let text = String::from_utf8_lossy(bytes(pointer, length)).into_owned();
    match choice.encoder(48000.0) {
        Ok(encoder) => Speaker::with_encoder(encoder, 0)
            .seconds_for_text(&text)
            .unwrap_or(-1.0),
        Err(_) => -1.0,
    }
}

#[no_mangle]
pub extern "C" fn cricket_modem_fill(handle: u32, pointer: *mut f32, length: usize) -> u32 {
    with(&MODEMS, handle, |m| {
        m.speaker.fill(floats(pointer, length));
        m.speaker.queued_frames() as u32
    })
}

#[no_mangle]
pub extern "C" fn cricket_modem_listen(handle: u32, pointer: *mut f32, length: usize) -> u32 {
    with(&MODEMS, handle, |m| {
        let heard = m.listener.push_all(floats(pointer, length));
        m.heard.extend(heard);
        m.heard.len() as u32
    })
}

#[no_mangle]
pub extern "C" fn cricket_modem_take(handle: u32) -> usize {
    let next = with(&MODEMS, handle, |m| {
        (!m.heard.is_empty()).then(|| m.heard.remove(0))
    });
    match next {
        Some(heard) => {
            let kind = match heard.kind {
                HeardKind::Packet => 0u8,
                HeardKind::PlainText => 1u8,
                HeardKind::GarbledPlainText => 2u8,
            };
            let mut out = vec![heard.slot as u8, kind];
            out.extend(heard.packet);
            set_result(out)
        }
        None => set_result(Vec::new()),
    }
}

#[no_mangle]
pub extern "C" fn cricket_modem_finished(handle: u32) -> u32 {
    with(&MODEMS, handle, |m| m.speaker.finished_frames())
}

#[no_mangle]
pub extern "C" fn cricket_modem_progress(handle: u32) -> usize {
    let progress = with(&MODEMS, handle, |m| m.speaker.progress());
    let text = match progress {
        Some(p) => format!(
            "{{\"frame\":{},\"position\":{},\"dataStart\":{},\"end\":{}}}",
            p.frame, p.position, p.data_start, p.end
        ),
        None => "null".to_string(),
    };
    set_result(text.into_bytes())
}

#[no_mangle]
pub extern "C" fn cricket_modem_busy(handle: u32) -> u32 {
    with(&MODEMS, handle, |m| {
        m.listener
            .busy_slots()
            .iter()
            .enumerate()
            .fold(
                0u32,
                |mask, (i, &b)| if b && i < 32 { mask | 1 << i } else { mask },
            )
    })
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn cricket_seconds_for(
    voice_code: u32,
    low_hz: f64,
    high_hz: f64,
    tones: u32,
    guard: u32,
    wpm: f64,
    packet_bytes: usize,
) -> f64 {
    let choice = Choice {
        code: voice_code,
        low_hz,
        high_hz,
        tones,
        guard,
        wpm,
    };
    match choice.encoder(48000.0) {
        Ok(encoder) => Speaker::with_encoder(encoder, 0).seconds_for(packet_bytes),
        Err(_) => -1.0,
    }
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn cricket_preferred_slot(
    voice_code: u32,
    low_hz: f64,
    high_hz: f64,
    tones: u32,
    guard: u32,
    wpm: f64,
    id: *const u8,
    busy: u32,
) -> i32 {
    let choice = Choice {
        code: voice_code,
        low_hz,
        high_hz,
        tones,
        guard,
        wpm,
    };
    let Ok(encoder) = choice.encoder(48000.0) else {
        return -1;
    };
    let slots = encoder.slots();
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes(id, 8) {
        hash = (hash ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    let start = (hash % slots as u64) as usize;
    (0..slots)
        .map(|n| (start + n) % slots)
        .find(|&slot| slot >= 32 || busy & (1 << slot) == 0)
        .map(|slot| slot as i32)
        .unwrap_or(-1)
}

#[no_mangle]
pub extern "C" fn cricket_identity_new(seed: *const u8) -> u32 {
    let seed: [u8; 32] = bytes(seed, 32).try_into().expect("a seed is 32 bytes");
    store(&IDENTITIES, Identity::from_seed(seed))
}

#[no_mangle]
pub extern "C" fn cricket_identity_describe(handle: u32) -> usize {
    let text = with(&IDENTITIES, handle, |i| {
        format!(
            "{{\"id\":\"{}\",\"key\":\"{}\"}}",
            hex(&i.id()),
            hex(&i.public_key())
        )
    });
    set_result(text.into_bytes())
}

fn shared_key(pointer: *const u8, present: u32) -> Option<SharedKey> {
    (present != 0).then(|| {
        SharedKey::from_bytes(
            bytes(pointer, 32)
                .try_into()
                .expect("a shared key is 32 bytes"),
        )
    })
}

#[no_mangle]
pub extern "C" fn cricket_key_from_passphrase(pointer: *const u8, length: usize) -> usize {
    let passphrase = String::from_utf8_lossy(bytes(pointer, length)).into_owned();
    set_result(SharedKey::from_passphrase(&passphrase).to_bytes().to_vec())
}

#[no_mangle]
pub extern "C" fn cricket_seal(
    handle: u32,
    shared: *const u8,
    encrypt: u32,
    seq: u32,
    payload: *const u8,
    payload_length: usize,
    dictionary: *const u8,
    dictionary_length: usize,
    include_key: u32,
) -> usize {
    let payload = bytes(payload, payload_length);
    let dictionary = bytes(dictionary, dictionary_length);
    let shared = shared_key(shared, encrypt);
    let packet = with(&IDENTITIES, handle, |i| {
        i.pack(shared.as_ref(), seq, payload, dictionary, include_key != 0)
    });
    set_result(packet)
}

#[no_mangle]
pub extern "C" fn cricket_inbox_new(
    shared: *const u8,
    has_key: u32,
    dictionary: *const u8,
    dictionary_length: usize,
) -> u32 {
    store(
        &INBOXES,
        Inbox::new(
            shared_key(shared, has_key),
            bytes(dictionary, dictionary_length),
        ),
    )
}

#[no_mangle]
pub extern "C" fn cricket_inbox_learn(handle: u32, key: *const u8) -> u32 {
    let key: [u8; KEY_BYTES] = bytes(key, KEY_BYTES).try_into().expect("a key is 32 bytes");
    with(&INBOXES, handle, |inbox| {
        u32::from(inbox.learn_key(key).is_some())
    })
}

#[no_mangle]
pub extern "C" fn cricket_inbox_mark_seen(handle: u32, sender: *const u8, seq: u32) {
    let sender: [u8; 8] = bytes(sender, 8).try_into().expect("an id is 8 bytes");
    with(&INBOXES, handle, |inbox| inbox.mark_seen(sender, seq))
}

#[no_mangle]
pub extern "C" fn cricket_inbox_open(handle: u32, packet: *const u8, length: usize) -> usize {
    let packet = bytes(packet, length).to_vec();
    let results = with(&INBOXES, handle, |inbox| inbox.open(&packet));
    let items: Vec<String> = results
        .into_iter()
        .map(|result| match result {
            Ok(m) => format!(
                "{{\"ok\":true,\"sender\":\"{}\",\"seq\":{},\"encrypted\":{},\"payload\":\"{}\",\"packet\":\"{}\"}}",
                hex(&m.sender),
                m.seq,
                m.encrypted,
                hex(&m.payload),
                hex(&m.packet)
            ),
            Err(refused) => {
                let reason = match refused {
                    Refused::Malformed => "malformed",
                    Refused::WrongKey => "wrong-key",
                    Refused::NoKey => "no-key",
                    Refused::BadSignature => "bad-signature",
                    Refused::Duplicate => "duplicate",
                    Refused::WaitingForKey => "waiting-for-key",
                };
                format!("{{\"ok\":false,\"reason\":\"{reason}\"}}")
            }
        })
        .collect();
    set_result(format!("[{}]", items.join(",")).into_bytes())
}
