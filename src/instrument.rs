use std::f64::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sweep {
    Linear,
    Ease,
    Arch,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Partial {
    pub start_hz: f64,
    pub end_hz: f64,
    pub sweep: Sweep,
    pub level: f64,
    pub decay_seconds: Option<f64>,
    pub pulses: usize,
    pub pulse_mask: u32,
}

impl Partial {
    pub fn steady(hz: f64, level: f64) -> Self {
        Self {
            start_hz: hz,
            end_hz: hz,
            sweep: Sweep::Linear,
            level,
            decay_seconds: None,
            pulses: 0,
            pulse_mask: 0,
        }
    }

    pub fn sweep(start_hz: f64, end_hz: f64, sweep: Sweep, level: f64) -> Self {
        Self {
            start_hz,
            end_hz,
            sweep,
            level,
            decay_seconds: None,
            pulses: 0,
            pulse_mask: 0,
        }
    }

    pub fn struck(start_hz: f64, end_hz: f64, level: f64, decay_seconds: f64) -> Self {
        Self {
            start_hz,
            end_hz,
            sweep: Sweep::Ease,
            level,
            decay_seconds: Some(decay_seconds),
            pulses: 0,
            pulse_mask: 0,
        }
    }

    pub fn hz_at(&self, u: f64) -> f64 {
        let shape = match self.sweep {
            Sweep::Linear => u,
            Sweep::Ease => (1.0 - (PI * u).cos()) / 2.0,
            Sweep::Arch => (PI * u).sin(),
        };
        self.start_hz + (self.end_hz - self.start_hz) * shape
    }

    pub fn pulsed(hz: f64, level: f64, pulses: usize) -> Self {
        Self {
            start_hz: hz,
            end_hz: hz,
            sweep: Sweep::Linear,
            level,
            decay_seconds: None,
            pulses,
            pulse_mask: u32::MAX,
        }
    }

    pub fn pulse_pattern(hz: f64, level: f64, pulses: usize, pulse_mask: u32) -> Self {
        Self {
            start_hz: hz,
            end_hz: hz,
            sweep: Sweep::Linear,
            level,
            decay_seconds: None,
            pulses,
            pulse_mask,
        }
    }

    fn template_envelope(&self, seconds: f64, u: f64) -> f64 {
        if self.pulses == 0 {
            return self.envelope(seconds, u).max(0.0);
        }
        let position = u * self.pulses as f64;
        let pulse = (position as usize).min(self.pulses - 1).min(31);
        let shape = pulse_shape(position.fract());
        if self.pulse_mask & (1 << pulse) == 0 {
            -shape
        } else {
            shape
        }
    }

    fn envelope(&self, seconds: f64, u: f64) -> f64 {
        if self.pulses > 0 {
            let position = u * self.pulses as f64;
            let pulse = (position as usize).min(self.pulses - 1).min(31);
            if self.pulse_mask & (1 << pulse) == 0 {
                return 0.0;
            }
            return pulse_shape(position.fract());
        }
        match self.decay_seconds {
            Some(decay) => {
                (seconds / 0.002).min(1.0) * (-seconds / decay).exp() * ((1.0 - u) / 0.05).min(1.0)
            }
            None => (PI * u).sin().powi(2),
        }
    }
}

fn pulse_shape(within: f64) -> f64 {
    if within < 0.6 {
        (PI * within / 0.6).sin().powi(2)
    } else {
        0.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rhythm {
    pub onsets_seconds: Vec<f64>,
    pub cycle_seconds: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Timing {
    pub period_seconds: f64,
    pub sounding_seconds: f64,
    pub phrase: usize,
    pub pause_seconds: f64,
    pub searches_per_symbol: usize,
    pub lock_threshold: f32,
    pub confirm_threshold: f32,
    pub rhythm: Option<Rhythm>,
}

pub trait Instrument: Send + Sync {
    fn name(&self) -> &str;

    fn slots(&self) -> usize;

    fn symbols(&self) -> usize;

    fn timing(&self) -> Timing;

    fn preamble(&self) -> Vec<usize>;

    fn partials(&self, slot: usize, symbol: usize) -> Vec<Partial>;

    fn drone(&self, _slot: usize) -> Vec<Partial> {
        Vec::new()
    }

    fn body(&self, _slot: usize, _symbol: usize) -> Vec<Partial> {
        Vec::new()
    }

    fn drive(&self) -> f64 {
        0.0
    }

    fn band(&self, slot: usize) -> (f64, f64) {
        let mut low = f64::MAX;
        let mut high = 0.0f64;
        for symbol in 0..self.symbols() {
            for p in self.partials(slot, symbol) {
                low = low.min(p.start_hz.min(p.end_hz));
                high = high.max(p.start_hz.max(p.end_hz));
            }
        }
        (low, high)
    }
}

pub fn check(instrument: &dyn Instrument) -> Result<(), String> {
    let symbols = instrument.symbols();
    if !(2..=16).contains(&symbols) || !symbols.is_power_of_two() {
        return Err(format!(
            "{}: symbols must be 2, 4, 8 or 16",
            instrument.name()
        ));
    }
    if instrument.slots() == 0 {
        return Err(format!("{}: needs at least one slot", instrument.name()));
    }
    let timing = instrument.timing();
    if !(timing.sounding_seconds > 0.0 && timing.sounding_seconds <= timing.period_seconds) {
        return Err(format!(
            "{}: a symbol must sound for at most its period",
            instrument.name()
        ));
    }
    let preamble = instrument.preamble();
    if preamble.len() < 4 || preamble.iter().any(|&s| s >= symbols) {
        return Err(format!(
            "{}: the start pattern needs at least 4 valid symbols",
            instrument.name()
        ));
    }
    for slot in 0..instrument.slots() {
        for symbol in 0..symbols {
            if instrument.partials(slot, symbol).is_empty() {
                return Err(format!(
                    "{}: symbol {symbol} in slot {slot} has no partials",
                    instrument.name()
                ));
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn render(
    instrument: &dyn Instrument,
    slot: usize,
    symbol: usize,
    rate: f64,
    length: usize,
    sweep_length: usize,
    out: &mut [f32],
    level: f32,
) {
    let mut sound = vec![0.0f64; length];
    let mut partials = instrument.partials(slot, symbol);
    partials.extend(instrument.body(slot, symbol));
    for partial in partials {
        let mut phase = 0.0f64;
        for (n, value) in sound.iter_mut().enumerate() {
            let u = (n as f64 + 0.5) / length as f64;
            let sweep = ((n as f64 + 0.5) / sweep_length.max(1) as f64).min(1.0);
            phase = (phase + TAU * partial.hz_at(sweep) / rate) % TAU;
            *value += partial.level * partial.envelope(n as f64 / rate, u) * phase.sin();
        }
    }
    let drive = instrument.drive();
    for (n, value) in sound.into_iter().enumerate() {
        let shaped = if drive > 0.0 {
            (drive * value).tanh() / drive.tanh()
        } else {
            value
        };
        if let Some(sample) = out.get_mut(n) {
            *sample += level * shaped as f32;
        }
    }
}

pub fn render_drone(
    instrument: &dyn Instrument,
    slot: usize,
    rate: f64,
    out: &mut [f32],
    level: f32,
) {
    let drone = instrument.drone(slot);
    if drone.is_empty() {
        return;
    }
    let ramp = 0.03 * rate;
    let total = out.len();
    for partial in drone {
        let mut phase = 0.0f64;
        for (n, sample) in out.iter_mut().enumerate() {
            phase = (phase + TAU * partial.start_hz / rate) % TAU;
            let edge = (n.min(total - 1 - n) as f64 / ramp).min(1.0);
            *sample += level * (partial.level * edge * phase.sin()) as f32;
        }
    }
}

pub fn templates(
    instrument: &dyn Instrument,
    slot: usize,
    symbol: usize,
    rate: f64,
    window: usize,
) -> Vec<Vec<(f32, f32)>> {
    instrument
        .partials(slot, symbol)
        .into_iter()
        .map(|partial| {
            let mut phase = 0.0f64;
            (0..window)
                .map(|n| {
                    let u = (n as f64 + 0.5) / window as f64;
                    phase = (phase + TAU * partial.hz_at(u) / rate) % TAU;
                    let window = if partial.pulses > 0 {
                        1.0
                    } else {
                        (PI * u).sin().max(0.05)
                    };
                    let weight = partial.template_envelope(n as f64 / rate, u) * window;
                    ((weight * phase.cos()) as f32, (weight * phase.sin()) as f32)
                })
                .collect()
        })
        .collect()
}

pub struct Bird;

impl Instrument for Bird {
    fn name(&self) -> &str {
        "bird"
    }

    fn slots(&self) -> usize {
        4
    }

    fn symbols(&self) -> usize {
        8
    }

    fn timing(&self) -> Timing {
        Timing {
            period_seconds: 0.060,
            sounding_seconds: 0.040,
            phrase: 6,
            pause_seconds: 0.150,
            searches_per_symbol: 16,
            lock_threshold: 0.35,
            confirm_threshold: 0.55,
            rhythm: None,
        }
    }

    fn preamble(&self) -> Vec<usize> {
        vec![1, 6, 0, 7, 3, 4]
    }

    fn partials(&self, slot: usize, symbol: usize) -> Vec<Partial> {
        let lo = 3000.0 + 843.75 * slot as f64;
        let hi = lo + 703.125;
        let mid = (lo + hi) / 2.0;
        let (start, end, sweep) = match symbol {
            0 => (lo, hi, Sweep::Ease),
            1 => (hi, lo, Sweep::Ease),
            2 => (lo, mid, Sweep::Ease),
            3 => (mid, lo, Sweep::Ease),
            4 => (mid, hi, Sweep::Ease),
            5 => (hi, mid, Sweep::Ease),
            6 => (lo, hi, Sweep::Arch),
            _ => (hi, lo, Sweep::Arch),
        };
        vec![Partial::sweep(start, end, sweep, 1.0)]
    }
}

pub struct Drums;

const DRUM_KITS: [f64; 1] = [180.0];

impl Instrument for Drums {
    fn name(&self) -> &str {
        "drums"
    }

    fn slots(&self) -> usize {
        DRUM_KITS.len()
    }

    fn symbols(&self) -> usize {
        8
    }

    fn timing(&self) -> Timing {
        Timing {
            period_seconds: 60.0 / 140.0 / 4.0,
            sounding_seconds: 0.075,
            phrase: usize::MAX,
            pause_seconds: 0.0,
            searches_per_symbol: 16,
            lock_threshold: 0.35,
            confirm_threshold: 0.5,
            rhythm: None,
        }
    }

    fn preamble(&self) -> Vec<usize> {
        vec![7, 6, 7, 6, 0, 3, 2, 1]
    }

    fn partials(&self, slot: usize, symbol: usize) -> Vec<Partial> {
        let f = DRUM_KITS[slot];
        match symbol {
            0 => vec![Partial::struck(2.6 * f, 0.9 * f, 1.0, 0.05)],
            1 => vec![Partial::struck(1.6 * f, 1.25 * f, 1.0, 0.07)],
            2 => vec![Partial::struck(2.1 * f, 1.7 * f, 1.0, 0.065)],
            3 => vec![Partial::struck(2.9 * f, 2.35 * f, 1.0, 0.06)],
            4 => vec![
                Partial::struck(3.8 * f, 3.5 * f, 1.0, 0.04),
                Partial::struck(7.3 * f, 7.1 * f, 0.5, 0.03),
            ],
            5 => vec![
                Partial::struck(5.4 * f, 5.4 * f, 0.8, 0.07),
                Partial::struck(8.1 * f, 8.1 * f, 0.6, 0.06),
            ],
            6 => vec![Partial::struck(10.2 * f, 9.8 * f, 1.0, 0.03)],
            _ => vec![Partial::struck(13.5 * f, 13.5 * f, 1.0, 0.035)],
        }
    }
}

pub struct Didgeridoo;

const DRONES: [f64; 2] = [73.4, 98.0];

impl Instrument for Didgeridoo {
    fn name(&self) -> &str {
        "didgeridoo"
    }

    fn slots(&self) -> usize {
        DRONES.len()
    }

    fn symbols(&self) -> usize {
        8
    }

    fn timing(&self) -> Timing {
        Timing {
            period_seconds: 0.18,
            sounding_seconds: 0.18,
            phrase: usize::MAX,
            pause_seconds: 0.0,
            searches_per_symbol: 12,
            lock_threshold: 0.4,
            confirm_threshold: 0.5,
            rhythm: None,
        }
    }

    fn preamble(&self) -> Vec<usize> {
        vec![0, 4, 2, 6, 6, 2, 4, 0]
    }

    fn partials(&self, slot: usize, symbol: usize) -> Vec<Partial> {
        let f = DRONES[slot];
        let first = 3 + 3 * symbol;
        (first..first + 3)
            .map(|h| Partial::steady(h as f64 * f, if h == first + 1 { 0.6 } else { 0.35 }))
            .collect()
    }

    fn drone(&self, slot: usize) -> Vec<Partial> {
        let f = DRONES[slot];
        vec![Partial::steady(f, 0.35), Partial::steady(2.0 * f, 0.25)]
    }
}

pub struct MetalGuitar;

const CHUGS: [f64; 4] = [0.0, 1.0, 2.0, 3.0];

impl Instrument for MetalGuitar {
    fn name(&self) -> &str {
        "metal"
    }

    fn slots(&self) -> usize {
        1
    }

    fn symbols(&self) -> usize {
        4
    }

    fn timing(&self) -> Timing {
        Timing {
            period_seconds: 0.1,
            sounding_seconds: 0.09,
            phrase: 16,
            pause_seconds: 0.2,
            searches_per_symbol: 12,
            lock_threshold: 0.4,
            confirm_threshold: 0.5,
            rhythm: None,
        }
    }

    fn preamble(&self) -> Vec<usize> {
        vec![0, 0, 3, 0, 2, 1, 3, 0]
    }

    fn partials(&self, _slot: usize, symbol: usize) -> Vec<Partial> {
        let root = 82.41 * 2f64.powf(CHUGS[symbol] / 12.0);
        [(3.0, 0.6), (4.0, 0.5), (6.0, 0.4)]
            .iter()
            .map(|&(m, level)| Partial::struck(root * m, root * m, level, 0.1))
            .collect()
    }

    fn body(&self, _slot: usize, symbol: usize) -> Vec<Partial> {
        let root = 82.41 * 2f64.powf(CHUGS[symbol] / 12.0);
        [(1.0, 0.8), (1.5, 0.6), (2.0, 0.5)]
            .iter()
            .map(|&(m, level)| Partial::struck(root * m, root * m, level, 0.1))
            .collect()
    }

    fn drive(&self) -> f64 {
        6.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_instruments_are_well_formed() {
        for instrument in [
            &Bird as &dyn Instrument,
            &Drums,
            &Didgeridoo,
            &MetalGuitar,
            &GFunk,
            &Vocalese,
            &Crickets,
        ] {
            check(instrument).unwrap();
        }
    }
}

#[cfg(test)]
mod confusion {
    use super::*;

    pub fn matrix(instrument: &dyn Instrument, slot: usize) -> Vec<Vec<f64>> {
        let rate = 48000.0;
        let length = (instrument.timing().sounding_seconds * rate).round() as usize;
        (0..instrument.symbols())
            .map(|symbol| {
                let mut sound = vec![0.0f32; length];
                render(
                    instrument, slot, symbol, rate, length, length, &mut sound, 0.5,
                );
                let scores: Vec<f64> = (0..instrument.symbols())
                    .map(|other| {
                        templates(instrument, slot, other, rate, length)
                            .iter()
                            .map(|t| {
                                let (mut i, mut q) = (0.0f64, 0.0f64);
                                for (n, &x) in sound.iter().enumerate() {
                                    i += (x * t[n].0) as f64;
                                    q += (x * t[n].1) as f64;
                                }
                                i * i + q * q
                            })
                            .sum()
                    })
                    .collect();
                let total: f64 = scores.iter().sum();
                scores.iter().map(|s| s / total).collect()
            })
            .collect()
    }

    #[test]
    fn print_confusion() {
        for instrument in [
            &Drums as &dyn Instrument,
            &Didgeridoo,
            &MetalGuitar,
            &GFunk,
            &Vocalese,
            &Crickets,
        ] {
            println!("{}:", instrument.name());
            for row in matrix(instrument, 0) {
                println!(
                    "  {}",
                    row.iter()
                        .map(|v| format!("{v:.2}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
        }
    }
}

pub struct GFunk;

const WHINE_BASES: [f64; 2] = [660.0, 1800.0];
const G_FUNK_BPM: f64 = 95.0;
const G_FUNK_GROOVE: [f64; 6] = [0.0, 3.0, 6.0, 8.0, 12.0, 13.0];
const WHINE_STEPS: [f64; 8] = [0.0, 2.0, 3.0, 5.0, 6.0, 7.0, 10.0, 11.0];

impl Instrument for GFunk {
    fn name(&self) -> &str {
        "gfunk"
    }

    fn slots(&self) -> usize {
        WHINE_BASES.len()
    }

    fn symbols(&self) -> usize {
        8
    }

    fn timing(&self) -> Timing {
        let sixteenth = 60.0 / G_FUNK_BPM / 4.0;
        Timing {
            period_seconds: sixteenth,
            sounding_seconds: sixteenth * 0.9,
            phrase: usize::MAX,
            pause_seconds: 0.0,
            searches_per_symbol: 12,
            lock_threshold: 0.4,
            confirm_threshold: 0.5,
            rhythm: Some(Rhythm {
                onsets_seconds: G_FUNK_GROOVE.iter().map(|&step| step * sixteenth).collect(),
                cycle_seconds: 16.0 * sixteenth,
            }),
        }
    }

    fn preamble(&self) -> Vec<usize> {
        vec![0, 2, 4, 7, 5, 3, 1, 6]
    }

    fn partials(&self, slot: usize, symbol: usize) -> Vec<Partial> {
        let note = WHINE_BASES[slot] * 2f64.powf(WHINE_STEPS[symbol] / 12.0);
        vec![Partial::struck(note * 0.94, note, 1.0, 1.2)]
    }
}

pub struct Vocalese;

const VOCALESE_ROOT: f64 = 196.0;
const VOCALESE_STEPS: [f64; 8] = [0.0, 2.0, 4.0, 5.0, 7.0, 9.0, 10.0, 11.0];
const VOCALESE_BPM: f64 = 120.0;
const VOCALESE_GROOVE: [f64; 8] = [0.0, 1.0, 2.0, 3.0, 6.0, 7.0, 8.0, 9.0];
const VOWEL_O: [(f64, f64); 2] = [(450.0, 1.0), (800.0, 0.6)];

fn sung(hz: f64) -> f64 {
    0.15 + VOWEL_O
        .iter()
        .map(|&(formant, strength)| strength / (1.0 + ((hz - formant) / 120.0).powi(2)))
        .sum::<f64>()
}

impl Vocalese {
    fn harmonics(&self, symbol: usize, numbers: std::ops::RangeInclusive<usize>) -> Vec<Partial> {
        let note = VOCALESE_ROOT * 2f64.powf(VOCALESE_STEPS[symbol] / 12.0);
        numbers
            .map(|h| {
                let hz = note * h as f64;
                Partial::struck(hz * 0.98, hz, sung(hz), 1.5)
            })
            .collect()
    }
}

impl Instrument for Vocalese {
    fn name(&self) -> &str {
        "vocalese"
    }

    fn slots(&self) -> usize {
        1
    }

    fn symbols(&self) -> usize {
        8
    }

    fn timing(&self) -> Timing {
        let triplet = 60.0 / VOCALESE_BPM / 3.0;
        Timing {
            period_seconds: triplet,
            sounding_seconds: triplet * 0.9,
            phrase: usize::MAX,
            pause_seconds: 0.0,
            searches_per_symbol: 12,
            lock_threshold: 0.4,
            confirm_threshold: 0.5,
            rhythm: Some(Rhythm {
                onsets_seconds: VOCALESE_GROOVE.iter().map(|&step| step * triplet).collect(),
                cycle_seconds: 12.0 * triplet,
            }),
        }
    }

    fn preamble(&self) -> Vec<usize> {
        vec![4, 2, 0, 2, 4, 4, 7, 4]
    }

    fn partials(&self, _slot: usize, symbol: usize) -> Vec<Partial> {
        self.harmonics(symbol, 1..=4)
    }

    fn body(&self, _slot: usize, symbol: usize) -> Vec<Partial> {
        self.harmonics(symbol, 5..=8)
    }
}

pub struct Crickets;

const CRICKET_PITCHES_HZ: [f64; 4] = [3900.0, 4250.0, 4600.0, 4950.0];
const CRICKET_PULSE_POSITIONS: usize = 5;
const CRICKET_PULSE_PATTERNS: [u32; 8] = [
    0b00111, 0b01011, 0b10011, 0b01101, 0b10101, 0b11001, 0b01110, 0b10110,
];

impl Instrument for Crickets {
    fn name(&self) -> &str {
        "crickets"
    }

    fn slots(&self) -> usize {
        CRICKET_PITCHES_HZ.len()
    }

    fn symbols(&self) -> usize {
        CRICKET_PULSE_PATTERNS.len()
    }

    fn timing(&self) -> Timing {
        Timing {
            period_seconds: 0.3,
            sounding_seconds: 0.16,
            phrase: usize::MAX,
            pause_seconds: 0.0,
            searches_per_symbol: 24,
            lock_threshold: 0.4,
            confirm_threshold: 0.5,
            rhythm: None,
        }
    }

    fn preamble(&self) -> Vec<usize> {
        vec![0, 7, 3, 5, 1, 6, 2, 4]
    }

    fn partials(&self, slot: usize, symbol: usize) -> Vec<Partial> {
        vec![Partial::pulse_pattern(
            CRICKET_PITCHES_HZ[slot],
            1.0,
            CRICKET_PULSE_POSITIONS,
            CRICKET_PULSE_PATTERNS[symbol],
        )]
    }
}
