use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use crate::band::BandPlan;
use crate::frame;
use crate::instrument::{self, Instrument};
use crate::morse::{self, Morse};
use crate::port::{Decoder, Encoder, Heard, HeardKind, Rendered};
use crate::wave;

const RAMP_SECONDS: f64 = 0.005;
const GLIDE_SECONDS: f64 = 0.006;
const GAP_SECONDS: f64 = 0.12;
const RING_HOPS: usize = 128;
const BUSY_SECONDS: f64 = 3.0;

type Template = Vec<(f32, f32)>;
type SlotTemplates = Vec<Vec<Vec<Template>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voice {
    Tones,
    Bird,
    Wave,
    Bass,
    Drums,
    Didgeridoo,
    Metal,
    Morse,
    GFunk,
    Vocalese,
    Ultrasonic,
    Crickets,
}

impl Voice {
    pub fn default_plan(self) -> BandPlan {
        match self {
            Voice::Tones => BandPlan::channel(2),
            Voice::Ultrasonic => {
                BandPlan::new(17500.0, 19900.0, 4, 2).expect("the ultrasonic band is valid")
            }
            Voice::Bird => BandPlan::new(3000.0, 7000.0, 16, 2).expect("the bird band is valid"),
            Voice::Wave => BandPlan::new(1000.0, 6000.0, 16, 2).expect("the wave band is valid"),
            Voice::Bass => BandPlan::bass(100.0, 300.0, 4, 2).expect("the bass band is valid"),
            _ => BandPlan::channel(2),
        }
    }

    pub fn instrument(self) -> Option<Arc<dyn Instrument>> {
        match self {
            Voice::Bird => Some(Arc::new(instrument::Bird)),
            Voice::Drums => Some(Arc::new(instrument::Drums)),
            Voice::Didgeridoo => Some(Arc::new(instrument::Didgeridoo)),
            Voice::Metal => Some(Arc::new(instrument::MetalGuitar)),
            Voice::GFunk => Some(Arc::new(instrument::GFunk)),
            Voice::Vocalese => Some(Arc::new(instrument::Vocalese)),
            Voice::Crickets => Some(Arc::new(instrument::Crickets)),
            Voice::Tones | Voice::Wave | Voice::Bass | Voice::Morse | Voice::Ultrasonic => None,
        }
    }

    pub const ALL: [Voice; 12] = [
        Voice::Wave,
        Voice::Tones,
        Voice::Bird,
        Voice::Bass,
        Voice::Drums,
        Voice::Didgeridoo,
        Voice::Metal,
        Voice::Morse,
        Voice::GFunk,
        Voice::Vocalese,
        Voice::Ultrasonic,
        Voice::Crickets,
    ];

    pub fn from_name(name: &str) -> Option<Voice> {
        Voice::ALL.into_iter().find(|voice| voice.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Voice::Tones => "tones",
            Voice::Ultrasonic => "ultrasonic",
            Voice::Bird => "bird",
            Voice::Wave => "wave",
            Voice::Bass => "bass",
            Voice::Drums => "drums",
            Voice::Didgeridoo => "didgeridoo",
            Voice::Metal => "metal",
            Voice::Morse => "morse",
            Voice::GFunk => "gfunk",
            Voice::Vocalese => "vocalese",
            Voice::Crickets => "crickets",
        }
    }

    pub fn encoder(self, sample_rate: f64, plan: BandPlan) -> Box<dyn Encoder> {
        if self == Voice::Morse {
            return Morse::new(morse::DEFAULT_WPM, sample_rate).encoder();
        }
        Box::new(SymbolEncoder {
            sound: Sound::new(self, plan, sample_rate),
        })
    }

    pub fn decoder(
        self,
        sample_rate: f64,
        plan: BandPlan,
        own_slot: Option<usize>,
    ) -> Box<dyn Decoder> {
        if self == Voice::Morse {
            return Morse::new(morse::DEFAULT_WPM, sample_rate).decoder(own_slot);
        }
        Box::new(SymbolDecoder::new(self, sample_rate, plan, own_slot))
    }

    pub fn slots(self) -> usize {
        if self == Voice::Morse {
            return morse::PITCHES_HZ.len();
        }
        match self.instrument() {
            Some(instrument) => instrument.slots(),
            None => self.default_plan().slots(),
        }
    }
}

#[derive(Clone)]
struct Sound {
    voice: Voice,
    instrument: Option<Arc<dyn Instrument>>,
    slots: usize,
    plan: BandPlan,
    rate: f64,
    alphabet: usize,
    period: f64,
    sounding: f64,
    phrase: usize,
    pause: f64,
    window: usize,
    leader: usize,
    hops_per_symbol: usize,
    lock_threshold: f32,
    confirm_threshold: f32,
    glide: f64,
    repeats: usize,
    rhythm: Option<(Vec<f64>, f64)>,
}

impl Sound {
    fn new(voice: Voice, plan: BandPlan, rate: f64) -> Self {
        if let Some(instrument) = voice.instrument() {
            return Sound::played_by(voice, instrument, rate);
        }
        match voice {
            Voice::Tones | Voice::Wave | Voice::Ultrasonic => Sound {
                voice,
                instrument: None,
                slots: plan.slots(),
                plan,
                rate,
                alphabet: if voice == Voice::Wave {
                    plan.tones_per_slot / 2
                } else {
                    plan.tones_per_slot
                },
                period: 0.032 * rate,
                sounding: 0.032 * rate,
                phrase: usize::MAX,
                pause: 0.0,
                window: (rate / plan.spacing_hz).round() as usize,
                leader: 3,
                hops_per_symbol: 8,
                lock_threshold: 0.45,
                confirm_threshold: 0.55,
                glide: GLIDE_SECONDS * rate,
                repeats: 1,
                rhythm: None,
            },
            Voice::Bass => Sound {
                voice,
                instrument: None,
                slots: plan.slots(),
                plan,
                rate,
                alphabet: plan.tones_per_slot,
                period: 0.128 * rate,
                sounding: 0.128 * rate,
                phrase: usize::MAX,
                pause: 0.0,
                window: (rate / plan.spacing_hz).round() as usize,
                leader: 3,
                hops_per_symbol: 8,
                lock_threshold: 0.45,
                confirm_threshold: 0.55,
                glide: 0.024 * rate,
                repeats: 2,
                rhythm: None,
            },
            _ => {
                unreachable!("instrument and morse voices are not built from a band plan")
            }
        }
    }

    fn played_by(voice: Voice, instrument: Arc<dyn Instrument>, rate: f64) -> Self {
        let timing = instrument.timing();
        Sound {
            voice,
            slots: instrument.slots(),
            plan: BandPlan::channel(2),
            rate,
            alphabet: instrument.symbols(),
            period: timing.period_seconds * rate,
            sounding: timing.sounding_seconds * rate,
            phrase: timing.phrase.max(1),
            pause: timing.pause_seconds * rate,
            window: (timing.sounding_seconds * rate).round() as usize,
            leader: 0,
            hops_per_symbol: timing.searches_per_symbol.max(4),
            lock_threshold: timing.lock_threshold,
            confirm_threshold: timing.confirm_threshold,
            glide: 0.0,
            repeats: 1,
            rhythm: timing.rhythm.as_ref().map(|r| {
                (
                    r.onsets_seconds.iter().map(|s| s * rate).collect(),
                    r.cycle_seconds * rate,
                )
            }),
            instrument: Some(instrument),
        }
    }

    fn name(&self) -> &str {
        match &self.instrument {
            Some(instrument) => instrument.name(),
            None => self.voice.name(),
        }
    }

    fn bits(&self) -> usize {
        self.alphabet.trailing_zeros() as usize
    }

    fn preamble(&self) -> Vec<usize> {
        if let Some(instrument) = &self.instrument {
            return instrument.preamble();
        }
        match (self.voice, self.alphabet) {
            (_, 2) => vec![0, 1, 1, 0, 1, 0, 0, 1],
            (_, tones) => [0, 2, 3, 1, 1, 3, 2, 0]
                .iter()
                .map(|t| t * (tones / 4))
                .collect(),
        }
    }

    fn carrier_hz(&self, slot: usize, k: usize) -> f64 {
        match self.voice {
            Voice::Wave => self.plan.tone_hz(slot, 2 * k),
            _ => self.plan.tone_hz(slot, k),
        }
    }

    fn wave_symbols(&self, data_bytes: usize) -> usize {
        wave::symbols_for(data_bytes, self.alphabet)
    }

    fn synthesize_wave(&self, slot: usize, frame_bytes: &[u8], amplitude: f32) -> Vec<f32> {
        let carriers = self.alphabet;
        let preamble = self.preamble();
        let mut opening = vec![preamble[0]; self.leader];
        opening.extend_from_slice(&preamble);
        let mut out = self.synthesize(slot, &opening, amplitude);
        let (header, body) = frame_bytes.split_at(frame::HEADER_BYTES);
        let mut rows = vec![vec![usize::MAX; carriers]];
        for part in [header, body] {
            rows.extend(wave::to_symbols(
                &wave::encode(&wave::bytes_to_bits(part)),
                carriers,
            ));
        }
        let first = opening.len();
        let end = (self.start(first + rows.len() - 1) + self.period).round() as usize;
        out.resize(end, 0.0);
        let level = amplitude as f64 / (carriers as f64).sqrt() * 0.9;
        let glide = GLIDE_SECONDS * self.rate;
        let ramp = RAMP_SECONDS * self.rate;
        let hz: Vec<f64> = (0..carriers).map(|k| self.carrier_hz(slot, k)).collect();
        let mut phase: Vec<f64> = (0..carriers)
            .map(|k| PI * (k * k) as f64 / carriers as f64)
            .collect();
        for (r, row) in rows.iter().enumerate() {
            let previous = phase.clone();
            if r > 0 {
                for k in 0..carriers {
                    phase[k] = (phase[k] + wave::phase_step(row[k])) % TAU;
                }
            }
            let from = self.start(first + r).round() as usize;
            let to = (self.start(first + r + 1).round() as usize).min(end);
            for (n, slot_sample) in out.iter_mut().enumerate().take(to).skip(from) {
                let into = (n - from) as f64;
                let blend = if into < glide {
                    (1.0 - (PI * into / glide).cos()) / 2.0
                } else {
                    1.0
                };
                let fade_in = if r == 0 { blend } else { 1.0 };
                let fade_out = ((end - 1 - n) as f64 / ramp).min(1.0);
                let t = n as f64 / self.rate;
                let mut sample = 0.0f64;
                for k in 0..carriers {
                    let mut step = phase[k] - previous[k];
                    if step > PI {
                        step -= TAU;
                    } else if step < -PI {
                        step += TAU;
                    }
                    let theta = if r == 0 {
                        phase[k]
                    } else {
                        previous[k] + step * blend
                    };
                    sample += (TAU * hz[k] * t + theta).cos();
                }
                *slot_sample += (level * fade_in * fade_out * sample) as f32;
            }
        }
        for sample in out.iter_mut() {
            *sample = sample.clamp(-1.0, 1.0);
        }
        out
    }

    fn start(&self, k: usize) -> f64 {
        match &self.rhythm {
            Some((onsets, cycle)) => (k / onsets.len()) as f64 * cycle + onsets[k % onsets.len()],
            None => k as f64 * self.period + (k / self.phrase) as f64 * self.pause,
        }
    }

    fn note_length(&self, k: usize) -> usize {
        match &self.rhythm {
            Some(_) => ((self.start(k + 1) - self.start(k)) * 0.92).round() as usize,
            None => self.sounding.round() as usize,
        }
    }

    fn decided_at(&self, k: usize) -> f64 {
        self.start(k) + self.sounding
    }

    pub(crate) fn band(&self, slot: usize) -> (f64, f64) {
        match &self.instrument {
            Some(instrument) => instrument.band(slot),
            None => (
                self.carrier_hz(slot, 0),
                self.carrier_hz(slot, self.alphabet - 1),
            ),
        }
    }

    fn synthesize(&self, slot: usize, symbols: &[usize], amplitude: f32) -> Vec<f32> {
        let total = (self.start(symbols.len()) + self.period).round() as usize;
        let mut out = vec![0.0f32; total];
        match self.voice {
            Voice::Tones | Voice::Wave | Voice::Bass | Voice::Ultrasonic => {
                let glide = self.glide;
                let ramp = RAMP_SECONDS * self.rate;
                let mut phase = 0.0f64;
                for (n, sample) in out.iter_mut().enumerate() {
                    let symbol = ((n as f64 / self.period) as usize).min(symbols.len() - 1);
                    let target = self.carrier_hz(slot, symbols[symbol]);
                    let into = n as f64 - symbol as f64 * self.period;
                    let hz = if symbol > 0 && into < glide {
                        let previous = self.carrier_hz(slot, symbols[symbol - 1]);
                        previous + (target - previous) * (1.0 - (PI * into / glide).cos()) / 2.0
                    } else {
                        target
                    };
                    phase = (phase + TAU * hz / self.rate) % TAU;
                    let envelope = ((n.min(total - 1 - n)) as f64 / ramp).min(1.0) as f32;
                    *sample = amplitude * envelope * phase.sin() as f32;
                }
            }
            _ => {
                let instrument = self.instrument.as_deref().expect("an instrument voice");
                let length = self.sounding.round() as usize;
                let loudest = (0..self.alphabet)
                    .map(|symbol| {
                        instrument
                            .partials(slot, symbol)
                            .iter()
                            .map(|p| p.level)
                            .sum::<f64>()
                    })
                    .fold(0.0f64, f64::max)
                    + instrument.drone(slot).iter().map(|p| p.level).sum::<f64>();
                let level = if instrument.drive() > 0.0 {
                    amplitude
                } else {
                    amplitude / loudest.max(1.0) as f32
                };
                for (k, &symbol) in symbols.iter().enumerate() {
                    let start = self.start(k).round() as usize;
                    if start < out.len() {
                        instrument::render(
                            instrument,
                            slot,
                            symbol,
                            self.rate,
                            self.note_length(k),
                            length,
                            &mut out[start..],
                            level,
                        );
                    }
                }
                instrument::render_drone(instrument, slot, self.rate, &mut out, level);
                for sample in out.iter_mut() {
                    *sample = sample.clamp(-1.0, 1.0);
                }
            }
        }
        out
    }

    fn references(&self) -> SlotTemplates {
        (0..self.slots)
            .map(|slot| {
                (0..self.alphabet)
                    .map(|symbol| match &self.instrument {
                        Some(instrument) => instrument::templates(
                            instrument.as_ref(),
                            slot,
                            symbol,
                            self.rate,
                            self.window,
                        ),
                        None => {
                            let hz = self.carrier_hz(slot, symbol);
                            vec![(0..self.window)
                                .map(|n| {
                                    let shape = 0.5
                                        - 0.5 * (TAU * (n as f64 + 0.5) / self.window as f64).cos();
                                    let angle = TAU * hz * n as f64 / self.rate;
                                    ((shape * angle.cos()) as f32, (shape * angle.sin()) as f32)
                                })
                                .collect()]
                        }
                    })
                    .collect()
            })
            .collect()
    }
}

pub fn bytes_to_symbols(bytes: &[u8], bits: usize) -> Vec<usize> {
    let mut symbols = Vec::with_capacity(bytes.len() * 8 / bits + 1);
    let mut acc = 0usize;
    let mut held = 0usize;
    for &b in bytes {
        acc = (acc << 8) | b as usize;
        held += 8;
        while held >= bits {
            held -= bits;
            symbols.push((acc >> held) & ((1 << bits) - 1));
        }
        acc &= (1 << held) - 1;
    }
    if held > 0 {
        symbols.push((acc << (bits - held)) & ((1 << bits) - 1));
    }
    symbols
}

fn symbols_for_bytes(bytes: usize, bits: usize) -> usize {
    (bytes * 8).div_ceil(bits)
}

fn symbols_to_bytes(symbols: &[usize], bits: usize, count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(count);
    let mut acc = 0usize;
    let mut held = 0usize;
    for &s in symbols {
        acc = (acc << bits) | s;
        held += bits;
        while held >= 8 && out.len() < count {
            held -= 8;
            out.push(((acc >> held) & 0xff) as u8);
        }
        acc &= (1 << held) - 1;
    }
    out
}

struct SymbolEncoder {
    sound: Sound,
}

impl SymbolEncoder {
    fn data_symbol_index(&self) -> usize {
        let opening = self.sound.leader + self.sound.preamble().len();
        if self.sound.voice == Voice::Wave {
            opening + 1
        } else {
            opening
        }
    }

    fn once(&self, slot: usize, frame_bytes: &[u8], level: f32) -> Vec<f32> {
        let mut out = if self.sound.voice == Voice::Wave {
            self.sound.synthesize_wave(slot, frame_bytes, level)
        } else {
            let preamble = self.sound.preamble();
            let mut symbols = vec![preamble[0]; self.sound.leader];
            symbols.extend_from_slice(&preamble);
            symbols.extend(bytes_to_symbols(frame_bytes, self.sound.bits()));
            self.sound.synthesize(slot, &symbols, level)
        };
        out.resize(out.len() + (GAP_SECONDS * self.sound.rate) as usize, 0.0);
        out
    }
}

impl Encoder for SymbolEncoder {
    fn name(&self) -> &str {
        self.sound.name()
    }

    fn slots(&self) -> usize {
        self.sound.slots
    }

    fn band(&self, slot: usize) -> (f64, f64) {
        self.sound.band(slot)
    }

    fn render(&self, slot: usize, frame_bytes: &[u8], level: f32) -> Rendered {
        let once = self.once(slot, frame_bytes, level);
        let mut samples = once.clone();
        for _ in 1..self.sound.repeats {
            samples.extend_from_slice(&once);
        }
        let end = samples.len() - (GAP_SECONDS * self.sound.rate) as usize;
        Rendered {
            samples,
            data_start: self.sound.start(self.data_symbol_index()).round() as usize,
            end,
        }
    }

    fn seconds_for(&self, frame_bytes: usize) -> f64 {
        let data_symbols = if self.sound.voice == Voice::Wave {
            1 + self.sound.wave_symbols(frame::HEADER_BYTES)
                + self.sound.wave_symbols(frame_bytes - frame::HEADER_BYTES)
        } else {
            symbols_for_bytes(frame_bytes, self.sound.bits())
        };
        let symbols = self.sound.leader + self.sound.preamble().len() + data_symbols;
        ((self.sound.start(symbols - 1) + self.sound.period) / self.sound.rate + GAP_SECONDS)
            * self.sound.repeats as f64
    }
}

pub struct Speaker {
    encoder: Box<dyn Encoder>,
    slot: usize,
    amplitude: f32,
    queue: VecDeque<Rendered>,
    current: Vec<f32>,
    position: usize,
    data_start: usize,
    sound_end: usize,
    frames_started: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub frame: u32,
    pub position: usize,
    pub data_start: usize,
    pub end: usize,
}

impl Speaker {
    pub fn new(voice: Voice, sample_rate: f64, plan: BandPlan, slot: usize) -> Self {
        Self::with_encoder(voice.encoder(sample_rate, plan), slot)
    }

    pub fn with_encoder(encoder: Box<dyn Encoder>, slot: usize) -> Self {
        assert!(slot < encoder.slots(), "slot {slot} is outside the voice");
        Self {
            encoder,
            slot,
            amplitude: 0.5,
            queue: VecDeque::new(),
            current: Vec::new(),
            position: 0,
            data_start: 0,
            sound_end: 0,
            frames_started: 0,
        }
    }

    pub fn voice_name(&self) -> &str {
        self.encoder.name()
    }

    pub fn set_slot(&mut self, slot: usize) {
        assert!(
            slot < self.encoder.slots(),
            "slot {slot} is outside the voice"
        );
        self.slot = slot;
    }

    pub fn slot(&self) -> usize {
        self.slot
    }

    pub fn slots(&self) -> usize {
        self.encoder.slots()
    }

    pub fn band(&self) -> (f64, f64) {
        self.encoder.band(self.slot)
    }

    pub fn set_volume(&mut self, amplitude: f32) {
        self.amplitude = amplitude.clamp(0.0, 1.0);
    }

    pub fn send(&mut self, packet: &[u8]) {
        let rendered = self
            .encoder
            .render(self.slot, &frame::encode(packet), self.amplitude);
        self.queue.push_back(rendered);
    }

    pub fn send_text(&mut self, text: &str) -> bool {
        match self.encoder.render_text(self.slot, text, self.amplitude) {
            Some(rendered) => {
                self.queue.push_back(rendered);
                true
            }
            None => false,
        }
    }

    pub fn seconds_for_text(&self, text: &str) -> Option<f64> {
        self.encoder.seconds_for_text(text)
    }

    pub fn finished_frames(&self) -> u32 {
        self.frames_started - u32::from(self.position < self.current.len())
    }

    pub fn progress(&self) -> Option<Progress> {
        (self.position < self.current.len()).then_some(Progress {
            frame: self.frames_started,
            position: self.position.min(self.sound_end),
            data_start: self.data_start,
            end: self.sound_end,
        })
    }

    pub fn is_idle(&self) -> bool {
        self.position >= self.current.len() && self.queue.is_empty()
    }

    pub fn queued_frames(&self) -> usize {
        self.queue.len() + usize::from(self.position < self.current.len())
    }

    pub fn seconds_for(&self, packet_bytes: usize) -> f64 {
        self.encoder
            .seconds_for(frame::encode(&vec![0u8; packet_bytes]).len())
    }

    pub fn fill(&mut self, out: &mut [f32]) {
        for sample in out.iter_mut() {
            if self.position >= self.current.len() {
                match self.queue.pop_front() {
                    Some(next) => {
                        self.current = next.samples;
                        self.position = 0;
                        self.data_start = next.data_start;
                        self.sound_end = next.end;
                        self.frames_started += 1;
                    }
                    None => {
                        *sample = 0.0;
                        continue;
                    }
                }
            }
            *sample = self.current[self.position];
            self.position += 1;
        }
    }

    pub fn frame_samples(&self, frame_bytes: &[u8]) -> Vec<f32> {
        self.encoder
            .render(self.slot, frame_bytes, self.amplitude)
            .samples
    }
}

enum State {
    Searching,
    Locking {
        hops: Vec<(f64, f32)>,
    },
    Reading {
        origin: f64,
        symbols: Vec<usize>,
        needed: usize,
        cells: Vec<(u64, Vec<(f64, f64)>)>,
    },
}

struct SlotReader {
    state: State,
    last_heard: f64,
}

struct SymbolDecoder {
    sound: Sound,
    own_slot: Option<usize>,
    hop_samples: f64,
    history: usize,
    samples: VecDeque<f32>,
    count: u64,
    next_hop_at: f64,
    hop: u64,
    rings: Vec<Vec<Vec<f32>>>,
    readers: Vec<SlotReader>,
    references: SlotTemplates,
}

impl SymbolDecoder {
    fn new(voice: Voice, sample_rate: f64, plan: BandPlan, own_slot: Option<usize>) -> Self {
        let sound = Sound::new(voice, plan, sample_rate);
        let slots = sound.slots;
        let references = sound.references();
        let hop_samples = sound.period / sound.hops_per_symbol as f64;
        let last = sound.preamble().len() - 1;
        let history = (sound.decided_at(last) - sound.decided_at(0) + 3.0 * hop_samples).ceil()
            as usize
            + sound.window;
        Self {
            hop_samples,
            history,
            samples: VecDeque::with_capacity(history + 1),
            count: 0,
            next_hop_at: sound.window as f64,
            hop: 0,
            rings: vec![vec![vec![0.0; sound.alphabet]; RING_HOPS]; slots],
            readers: (0..slots)
                .map(|_| SlotReader {
                    state: State::Searching,
                    last_heard: f64::NEG_INFINITY,
                })
                .collect(),
            references,
            own_slot,
            sound,
        }
    }

    fn set_own_slot(&mut self, slot: Option<usize>) {
        self.own_slot = slot;
    }

    fn busy_slots(&self) -> Vec<bool> {
        let now = self.count as f64 / self.sound.rate;
        self.readers
            .iter()
            .map(|r| !matches!(r.state, State::Searching) || now - r.last_heard < BUSY_SECONDS)
            .collect()
    }

    fn push(&mut self, input: &[f32]) -> Vec<(usize, Vec<u8>)> {
        let mut heard = Vec::new();
        let preamble_length = self.sound.preamble().len();
        for &x in input {
            if self.samples.len() == self.history {
                self.samples.pop_front();
            }
            self.samples.push_back(x);
            self.count += 1;
            let now = self.count as f64;
            for slot in 0..self.readers.len() {
                if let State::Reading {
                    origin,
                    ref symbols,
                    ..
                } = self.readers[slot].state
                {
                    if now >= origin + self.sound.decided_at(preamble_length + symbols.len()) {
                        if let Some(packet) = self.read_symbol(slot) {
                            heard.push((slot, packet));
                        }
                    }
                }
            }
            if now >= self.next_hop_at {
                self.next_hop_at += self.hop_samples;
                self.search_hop(now);
            }
        }
        heard
    }

    fn energies(&self, slot: usize) -> Vec<f32> {
        self.energies_ending(slot, 0)
    }

    fn energies_ending(&self, slot: usize, samples_ago: usize) -> Vec<f32> {
        let window = self.sound.window;
        let end = self.samples.len().saturating_sub(samples_ago);
        let start = end.saturating_sub(window);
        let offset = window - (end - start);
        let raw: Vec<f64> = self.references[slot]
            .iter()
            .map(|partials| {
                partials
                    .iter()
                    .map(|reference| {
                        let (mut i, mut q) = (0.0f64, 0.0f64);
                        for (n, &x) in self.samples.range(start..end).enumerate() {
                            let (c, s) = reference[n + offset];
                            i += (x * c) as f64;
                            q += (x * s) as f64;
                        }
                        i * i + q * q
                    })
                    .sum::<f64>()
            })
            .collect();
        let total: f64 = raw.iter().sum::<f64>() + 1e-12;
        raw.iter().map(|&e| (e / total) as f32).collect()
    }

    fn search_hop(&mut self, now: f64) {
        self.hop += 1;
        let index = (self.hop as usize) % RING_HOPS;
        let preamble = self.sound.preamble();
        let last = preamble.len() - 1;
        let span_hops = ((self.sound.decided_at(last) - self.sound.decided_at(0))
            / self.hop_samples)
            .round() as u64;
        for slot in 0..self.readers.len() {
            if Some(slot) == self.own_slot {
                continue;
            }
            let energies = self.energies(slot);
            self.rings[slot][index] = energies;
            if self.hop <= span_hops || matches!(self.readers[slot].state, State::Reading { .. }) {
                continue;
            }
            let score: f32 = preamble
                .iter()
                .enumerate()
                .map(|(i, &symbol)| {
                    let back = ((self.sound.decided_at(last) - self.sound.decided_at(i))
                        / self.hop_samples)
                        .round() as usize;
                    self.rings[slot][(self.hop as usize + RING_HOPS - back) % RING_HOPS][symbol]
                })
                .sum::<f32>()
                / preamble.len() as f32;
            let mut locked_at = None;
            let reader = &mut self.readers[slot];
            match &mut reader.state {
                State::Searching if score >= self.sound.lock_threshold => {
                    reader.state = State::Locking {
                        hops: vec![(now, score)],
                    };
                }
                State::Locking { hops } => {
                    if score >= self.sound.lock_threshold
                        && hops.len() < self.sound.hops_per_symbol - 2
                    {
                        hops.push((now, score));
                    } else {
                        let best = hops.iter().map(|h| h.1).fold(0.0f32, f32::max);
                        let top: Vec<f64> = hops
                            .iter()
                            .filter(|h| h.1 >= best * 0.9)
                            .map(|h| h.0)
                            .collect();
                        locked_at = Some(top.iter().sum::<f64>() / top.len() as f64);
                    }
                }
                _ => {}
            }
            if let Some(rough) = locked_at {
                let (center, confirmed) = self.refine(slot, rough, now);
                let reader = &mut self.readers[slot];
                if confirmed < self.sound.confirm_threshold {
                    reader.state = State::Searching;
                    continue;
                }
                let needed = if self.sound.voice == Voice::Wave {
                    1 + self.sound.wave_symbols(frame::HEADER_BYTES)
                } else {
                    symbols_for_bytes(frame::HEADER_BYTES, self.sound.bits())
                };
                reader.state = State::Reading {
                    origin: center - self.sound.decided_at(last),
                    symbols: Vec::new(),
                    needed,
                    cells: Vec::new(),
                };
                reader.last_heard = now / self.sound.rate;
            }
        }
    }

    fn refine(&self, slot: usize, rough: f64, now: f64) -> (f64, f32) {
        let preamble = self.sound.preamble();
        let last = preamble.len() - 1;
        let step = (self.sound.rate / 2000.0).max(1.0);
        let reach = self.hop_samples * 1.5;
        let mut best = (rough, f32::MIN);
        let mut offset = -reach;
        while offset <= reach {
            let end = rough + offset;
            if end <= now {
                let score: f32 = preamble
                    .iter()
                    .enumerate()
                    .map(|(i, &symbol)| {
                        let symbol_end =
                            end - (self.sound.decided_at(last) - self.sound.decided_at(i));
                        let ago = (now - symbol_end).round().max(0.0) as usize;
                        self.energies_ending(slot, ago)[symbol]
                    })
                    .sum();
                if score > best.1 {
                    best = (end, score);
                }
            }
            offset += step;
        }
        (best.0, best.1 / preamble.len() as f32)
    }

    fn read_symbol(&mut self, slot: usize) -> Option<Vec<u8>> {
        if self.sound.voice == Voice::Wave {
            return self.read_wave_symbol(slot);
        }
        let energies = self.energies(slot);
        let symbol = energies
            .iter()
            .enumerate()
            .fold(
                (0, f32::MIN),
                |best, (i, &e)| if e > best.1 { (i, e) } else { best },
            )
            .0;
        let bits = self.sound.bits();
        let now = self.count as f64 / self.sound.rate;
        let reader = &mut self.readers[slot];
        reader.last_heard = now;
        let State::Reading {
            symbols, needed, ..
        } = &mut reader.state
        else {
            return None;
        };
        symbols.push(symbol);
        if symbols.len() < *needed {
            return None;
        }
        let header_symbols = symbols_for_bytes(frame::HEADER_BYTES, bits);
        let header = symbols_to_bytes(&symbols[..header_symbols], bits, frame::HEADER_BYTES);
        let Some(body_bytes) = frame::length_after_header(&header) else {
            reader.state = State::Searching;
            return None;
        };
        let total = symbols_for_bytes(frame::HEADER_BYTES + body_bytes, bits);
        if symbols.len() < total {
            *needed = total;
            return None;
        }
        let all = symbols_to_bytes(symbols, bits, frame::HEADER_BYTES + body_bytes);
        reader.state = State::Searching;
        frame::decode(&all[..frame::HEADER_BYTES], &all[frame::HEADER_BYTES..])
    }

    fn read_wave_symbol(&mut self, slot: usize) -> Option<Vec<u8>> {
        let carriers = self.sound.alphabet;
        let cell = self.carrier_values(slot);
        let count = self.count;
        let now = count as f64 / self.sound.rate;
        let header_symbols = self.sound.wave_symbols(frame::HEADER_BYTES);
        let hz: Vec<f64> = (0..carriers)
            .map(|k| self.sound.carrier_hz(slot, k))
            .collect();
        let rate = self.sound.rate;
        let body_symbols = |bytes: usize| self.sound.wave_symbols(bytes);
        let reader = &mut self.readers[slot];
        reader.last_heard = now;
        let State::Reading {
            symbols,
            needed,
            cells,
            ..
        } = &mut reader.state
        else {
            return None;
        };
        symbols.push(0);
        cells.push((count, cell));
        if symbols.len() < *needed {
            return None;
        }
        let changes = phase_changes(cells, &hz, rate);
        let header_soft = wave::soft_bits(
            &changes[..header_symbols],
            carriers,
            wave::coded_bits(frame::HEADER_BYTES),
        );
        let header = wave::bits_to_bytes(&wave::decode(&header_soft, frame::HEADER_BYTES * 8));
        let Some(body_bytes) = frame::length_after_header(&header) else {
            reader.state = State::Searching;
            return None;
        };
        let total = 1 + header_symbols + body_symbols(body_bytes);
        if symbols.len() < total {
            *needed = total;
            return None;
        }
        let body_soft = wave::soft_bits(
            &changes[header_symbols..],
            carriers,
            wave::coded_bits(body_bytes),
        );
        let body = wave::bits_to_bytes(&wave::decode(&body_soft, body_bytes * 8));
        reader.state = State::Searching;
        frame::decode(&header, &body)
    }

    fn carrier_values(&self, slot: usize) -> Vec<(f64, f64)> {
        let window = self.sound.window;
        let end = self.samples.len();
        let start = end.saturating_sub(window);
        let offset = window - (end - start);
        self.references[slot]
            .iter()
            .map(|partials| {
                let reference = &partials[0];
                let (mut i, mut q) = (0.0f64, 0.0f64);
                for (n, &x) in self.samples.range(start..end).enumerate() {
                    let (c, s) = reference[n + offset];
                    i += (x * c) as f64;
                    q += (x * s) as f64;
                }
                (i, -q)
            })
            .collect()
    }
}

impl Decoder for SymbolDecoder {
    fn name(&self) -> &str {
        self.sound.name()
    }

    fn slots(&self) -> usize {
        self.sound.slots
    }

    fn push(&mut self, samples: &[f32]) -> Vec<Heard> {
        SymbolDecoder::push(self, samples)
            .into_iter()
            .map(|(slot, packet)| Heard {
                slot,
                kind: HeardKind::Packet,
                packet,
            })
            .collect()
    }

    fn busy_slots(&self) -> Vec<bool> {
        SymbolDecoder::busy_slots(self)
    }

    fn set_own_slot(&mut self, slot: Option<usize>) {
        SymbolDecoder::set_own_slot(self, slot)
    }
}

pub struct Listener {
    decoder: Box<dyn Decoder>,
}

impl Listener {
    pub fn new(voice: Voice, sample_rate: f64, plan: BandPlan, own_slot: Option<usize>) -> Self {
        Self::with_decoder(voice.decoder(sample_rate, plan, own_slot))
    }

    pub fn with_decoder(decoder: Box<dyn Decoder>) -> Self {
        Self { decoder }
    }

    pub fn voice_name(&self) -> &str {
        self.decoder.name()
    }

    pub fn set_own_slot(&mut self, slot: Option<usize>) {
        self.decoder.set_own_slot(slot);
    }

    pub fn busy_slots(&self) -> Vec<bool> {
        self.decoder.busy_slots()
    }

    pub fn push(&mut self, input: &[f32]) -> Vec<(usize, Vec<u8>)> {
        self.decoder
            .push(input)
            .into_iter()
            .filter(|heard| heard.kind == HeardKind::Packet)
            .map(|heard| (heard.slot, heard.packet))
            .collect()
    }

    pub fn push_all(&mut self, input: &[f32]) -> Vec<Heard> {
        self.decoder.push(input)
    }
}

fn phase_changes(cells: &[(u64, Vec<(f64, f64)>)], hz: &[f64], rate: f64) -> Vec<Vec<(f64, f64)>> {
    cells
        .windows(2)
        .map(|pair| {
            let (before_at, before) = &pair[0];
            let (now_at, now) = &pair[1];
            let elapsed = (now_at - before_at) as f64;
            (0..hz.len())
                .map(|k| {
                    let (a, b) = now[k];
                    let (c, d) = before[k];
                    let (re, im) = (a * c + b * d, b * c - a * d);
                    let turn = -TAU * hz[k] * elapsed / rate;
                    (
                        re * turn.cos() - im * turn.sin(),
                        re * turn.sin() + im * turn.cos(),
                    )
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_round_trip_through_bytes() {
        let bytes: Vec<u8> = (0..37).map(|i| (i * 53 + 1) as u8).collect();
        for bits in [1, 2, 3, 4] {
            let symbols = bytes_to_symbols(&bytes, bits);
            assert_eq!(
                symbols_to_bytes(&symbols, bits, bytes.len()),
                bytes,
                "{bits} bits"
            );
        }
    }
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    #[test]
    fn progress_moves_from_handshake_through_data_to_the_end() {
        for voice in [Voice::Tones, Voice::Bird, Voice::Wave] {
            let mut speaker = Speaker::new(voice, 48000.0, voice.default_plan(), 0);
            assert_eq!(speaker.progress(), None);
            speaker.send(&[1u8; 40]);
            let mut buffer = vec![0.0f32; 128];
            speaker.fill(&mut buffer);
            let first = speaker.progress().unwrap();
            assert_eq!(first.frame, 1);
            assert!(
                first.position < first.data_start && first.data_start < first.end,
                "{voice:?} {first:?}"
            );
            while speaker.progress().is_some() {
                speaker.fill(&mut buffer);
            }
            assert!(speaker.is_idle());
        }
    }
}
