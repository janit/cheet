mod band;
mod crc;
mod frame;
mod instrument;
mod lz;
mod modem;
pub mod morse;
mod packet;
mod port;
mod rs;
mod wave;

pub use band::{BandPlan, BASS_SPACING_HZ, TONE_SPACING_HZ};
pub use instrument::{check as check_instrument, Instrument, Partial, Rhythm, Sweep, Timing};
pub use modem::{Listener, Progress, Speaker, Voice};
pub use packet::{
    client_id, ClientId, Identity, Inbox, Message, Refused, SharedKey, ID_BYTES, KEY_BYTES,
    MAX_PAYLOAD, SIGNATURE_BYTES, TAG_BYTES,
};
pub use port::{Decoder, Encoder, Heard, HeardKind, Rendered};

pub mod compression {
    pub use crate::lz::{compress, decompress};
}

pub mod framing {
    pub use crate::frame::{decode, encode, length_after_header, HEADER_BYTES};
}

#[cfg(target_arch = "wasm32")]
mod wasm;
