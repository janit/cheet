#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    pub samples: Vec<f32>,
    pub data_start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeardKind {
    Packet,
    PlainText,
    GarbledPlainText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub slot: usize,
    pub kind: HeardKind,
    pub packet: Vec<u8>,
}

pub trait Encoder: Send {
    fn name(&self) -> &str;

    fn slots(&self) -> usize;

    fn band(&self, slot: usize) -> (f64, f64);

    fn render(&self, slot: usize, frame: &[u8], level: f32) -> Rendered;

    fn seconds_for(&self, frame_bytes: usize) -> f64;

    fn render_text(&self, _slot: usize, _text: &str, _level: f32) -> Option<Rendered> {
        None
    }

    fn seconds_for_text(&self, _text: &str) -> Option<f64> {
        None
    }
}

pub trait Decoder: Send {
    fn name(&self) -> &str;

    fn slots(&self) -> usize;

    fn push(&mut self, samples: &[f32]) -> Vec<Heard>;

    fn busy_slots(&self) -> Vec<bool>;

    fn set_own_slot(&mut self, slot: Option<usize>);
}
