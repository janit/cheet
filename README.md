# cricket

Signed, compressed messages over sound, encrypted or open. Every device sings in its own frequency band, so everyone can talk at the same time, and every device hears everyone else while it sings. No network needed: a speaker and a microphone are enough.

Voices:

| Voice | What it sounds like | At once | Data rate |
|---|---|---|---|
| `wave` | eight carriers, differential QPSK, Viterbi-decoded, the way Wi-Fi does it | 6 | about 180 bit/s |
| `tones` | steady tones, one at a time, like a 1960s modem | 4 | about 46 bit/s |
| `bird` | chirps in little phrases, like a bird singing | 4 | about 26 bit/s |
| `drums` | a drummer on kick, toms, congas, cowbell, woodblock and claves | 1 | about 21 bit/s |
| `metal` | chromatic palm-muted power chord chugs | 1 | about 13 bit/s |
| `didgeridoo` | a drone whose resonances move like vowels | 2 | about 12 bit/s |
| `gfunk` | the high, whiny portamento lead synth of G-funk, laid back at 95 BPM in a syncopated one-bar groove | 2 | about 5 bit/s |
| `vocalese` | a cheerful wordless singer going "tro-lo-lo-lo" in a bouncy triplet groove at 120 BPM, on notes the data picks | 1 | about 9 bit/s |
| `crickets` | a cricket chirping outside at a steady rhythm, about three chirps a second at one pitch, the sound of an awkward silence in a comedy; the message hides inside each chirp, in which three of five pulse positions sound; each device is its own cricket between 3.9 and 5 kHz | 4 | about 7 bit/s |
| `ultrasonic` | steady tones at 17.5 to 19.9 kHz, above what most adults hear; plenty of phone and laptop speakers and microphones filter these out | 8 | about 46 bit/s |
| `bass` | slow tones for subwoofers and PA systems, 100 to 300 Hz, every message sent twice | 3 | about 6 bit/s |
| `morse` | morse code, 5 to 100 words per minute (20 by default), each operator on their own pitch; open messages can go out as plain morse that anyone can read, even by ear | 6 | about 5 bit/s at 20 wpm |

Data rates are for a 1 KB message, after error correction, signing and encryption.

cricket is general purpose. It carries bytes with a sender, a message number and a signature, and knows nothing about what the bytes mean. It was written for the offline mode of [KorsoSQL](https://github.com/janit/korsosql)'s Piikki Pro, and it is meant to be usable for things like a peer-to-peer social network that keeps working without the internet.

**Status:** experimental. Everything below is tested in simulated rooms (several senders at once, a loud own speaker, echo, noise, different sample rates) and in a real browser audio pipeline with recorded sound as the microphone. It has not yet been tested between real phones in a real room.

## Try it

```
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/cricket.wasm js/
python3 -m http.server 8000
```

A public copy runs at https://crickets.256.fi/. To publish your own behind Caddy: `demo/deploy.sh your.domain user@host`.

Open `http://localhost:8000/demo/` on two or more devices (the microphone needs `localhost` or HTTPS), pick the same voice, band and passphrase on each, and press Start.

On an iPhone, open the page in Safari over HTTPS and allow the microphone. Call `createCricket` directly from a tap, before awaiting anything: iOS only starts sound from the tap itself. The page has to stay open on the screen; sound stopped by a call or the lock screen starts again when the page is back. This follows how iOS handles web audio and has not been tested on a real iPhone yet.

## Make your own voice

There are two ways to plug in a voice:

- **`Instrument`**: describe the sounds and let cricket do the rest. A voice says how many slots it has, how many symbols, the symbol timing (optionally a repeating rhythm of note starts, so notes can be held and syncopated), the start pattern, and which partials (tones that may sweep and decay) make up each symbol, optionally with a drone and distortion. cricket synthesizes it, finds the start pattern, keeps the timing, corrects errors and handles signing and encryption. `bird`, `drums`, `metal`, `didgeridoo`, `gfunk`, `vocalese` and `crickets` are written only against this trait. `check_instrument` tells you if your instrument is well formed.
- **`Encoder` and `Decoder`**: full control. An encoder turns a frame into samples for a slot and says where its data starts; a decoder takes samples and returns the packets it heard, with their slots. `morse` is written only against these traits, and every built-in voice goes through them too. Use them with `Speaker::with_encoder` and `Listener::with_decoder`.

### The name

The library was called cheet and its demo chitter until December 2026. Two strings inside the protocol keep the old name on purpose, so that messages made before the rename still open: the prefix every signature covers (`cheet/1`) and the prefix used to turn a passphrase into a key (`cheet/shared-key/1`).

### Plain morse

Open morse messages can also be sent as plain text: `cricket.sendPlainText("CQ DE KORSO")` in the browser, or `Speaker::send_text` in Rust. The text is keyed as standard morse as `KA HASH = TEXT = HASH AR`. Between the KA (-.-.-) and AR (.-.-.) prosigns, the text sits between two BT (-...-, written `=`) separators, with a 4-character hash of the text (the first 20 bits of its SHA-256, in base32) before and after it. A receiver hashes the text it heard and compares it with both, so a misheard letter shows up: it reports `HeardKind::PlainText` when they match and `HeardKind::GarbledPlainText` when they don't. The text can use letters, digits, the usual punctuation and Ä, Ö and Å, with lowercase sent as capitals and anything morse cannot express left out. Any morse decoder, or a person with a pencil, can read it. It is not signed, compressed or protected by error correction, so receivers report it as plain text, not as a message from a known sender. In the browser the message has `plain: true`, and `hashMatches` says whether the hash check passed. Encoders that can do this implement `Encoder::render_text`.

## Demo

`demo/`: send and receive in the browser, with a progress bar, every voice and setting, and a shareable address and QR code that carry the settings (including the passphrase). Live at https://crickets.256.fi/.

## Use it in a web page

```js
import { createCricket } from "./js/cricket.js";

const cricket = await createCricket({
  voice: "tones",
  band: [2000, 3000],
  passphrase: "our secret",
  dictionary: "text that your messages often contain",
  onMessage: (m) => console.log(m.sender, m.seq, m.encrypted, m.text),
});

cricket.send("moro!");
cricket.send("for everyone", { open: true });
cricket.relay(packetHeardEarlier);
```

| Option | Default | Meaning |
|---|---|---|
| `voice` | `"tones"` | `"wave"`, `"tones"` or `"bird"` |
| `band` | `[1000, 6000]` for wave, `[2000, 3000]` for tones, `[3000, 7000]` for bird | The channel: the range of frequencies everyone on it shares |
| `tonesPerSlot` | 16 for wave, 4 for tones, 16 for bird | Width of each client's slot, in tones. Wave puts a carrier on every other tone |
| `guard` | 2 | Empty tones between slots. More means more resistance to a loud own speaker, but fewer slots |
| `passphrase` or `key` | none | The shared key. Without one, everything sent is open and only open messages are heard |
| `dictionary` | empty | Text both ends share, used to compress messages. Must be the same everywhere |
| `volume` | 0.5 | Output level |

Pass `keepFree` (slot numbers counted from 0) to never take those slots, for example to leave one for a beacon that sings there.

Pass `onProgress` to follow outgoing messages: each event has the message's `seq` and `payload`, a `phase` (`waiting`, `handshake`, `sending` or `done`), `fraction` of the whole transmission, `dataFraction` of the data part and `secondsLeft`.

`createCricket` listens for two seconds, then takes the first free slot starting from one picked by its id. `cricket.send` returns the message number, the packet size and the seconds of sound it will take. Messages arrive with `sender`, `seq`, `encrypted`, `payload`, `text`, `packet` (for relaying) and `slot`.

The identity (an Ed25519 key) and the last message number are kept in `localStorage`.

## Use it from Rust

```rust
use cricket::{Identity, Inbox, Listener, SharedKey, Speaker, Voice};

let key = SharedKey::from_passphrase("our secret");
let me = Identity::from_seed(seed);
let packet = me.seal(&key, seq, b"moro!", b"", true);
let open = me.broadcast(seq + 1, b"for everyone", b"", false);

let voice = Voice::Tones;
let plan = voice.default_plan();
let mut speaker = Speaker::new(voice, 48000.0, plan, slot);
speaker.send(&packet);
speaker.fill(&mut output_samples);

let mut listener = Listener::new(voice, 48000.0, plan, Some(slot));
let mut inbox = Inbox::new(Some(key), b"");
for (slot, packet) in listener.push(&input_samples) {
    for message in inbox.open(&packet) { /* Ok(message) or Err(reason) */ }
}
```

## How it works

### Bands and slots

A channel is a frequency range, for example 2000–3000 Hz. It is cut into slots, one per client. Tones sit on a grid of 46.875 Hz, so tones on the grid don't disturb each other when each is measured over 1/46.875 s. A slot is `tonesPerSlot` tones followed by `guard` empty ones.

| Channel | Voice | Slots | Speed per client |
|---|---|---|---|
| 1000 Hz, 4 tones per slot, gap 2 | tones | 4 | 62.5 bit/s |
| 1000 Hz, 2 tones per slot, gap 1 | tones | 7 | 31 bit/s |
| 4000 Hz (3000–7000), 16 tones per slot, gap 2 | bird | 4 | 35 bit/s |
| 5000 Hz (1000–6000), 16 tones per slot, gap 2 | wave | 6 | 500 bit/s before error correction |

Each client sends only in its own slot and listens to all the others at once, which is how 1960s modems such as the Bell 103 talked both ways on one phone line. The idea of many senders sharing one band, each at its own offset, comes from amateur radio modes like FT8.

A device's own speaker is much louder in its own microphone than anyone else is. With the default gap of 2 tones, the slot next to yours is still decoded when your own speaker is about 28 dB louder than your neighbour (tested with room echo). A gap of 3 tones manages about 34 dB, with one slot fewer.

### Tones voice

Each symbol is one of 4 tones (2 bits) for 32 ms. The tone glides to the next one over the first 6 ms of a symbol, and the receiver ignores the first 10.7 ms, so echoes and glides don't matter. Receivers measure each tone with a Hann-windowed filter over the last 21.3 ms.

### Wave voice

Each slot has 8 carriers, two tones apart, all sounding at once. Every 32 ms each carrier turns its phase by one of four steps (π/4, 3π/4, 5π/4, 7π/4), which carries 2 bits per carrier: 16 bits per symbol. Receivers compare each carrier's phase with the previous symbol, so they need no calibration for the room or the speaker, and they correct for the exact number of samples between symbols, so different sample rates don't matter.

Before the phase changes, the data goes through a rate 1/2 convolutional code with constraint length 7 (the one Wi-Fi uses), and the receiver decodes it with a soft-decision Viterbi decoder that uses how sure it was about every bit. Neighbouring coded bits go to different carriers, so one frequency that the room swallows doesn't wipe out a run of bits. Reed–Solomon stays on top as an outer code, the way satellite TV (DVB-S) layers them.

Carriers are two tones apart and measured with a Hann window, which lets nothing through from exactly two tones away: the carriers don't disturb each other, and a loud neighbour leaks far less. With the default gap your own speaker can be about 28 dB louder than your neighbour.

A frame starts the same way as tones (lead-in and the 8-symbol pattern, as single tones), then one reference symbol with every carrier on, then the coded header and body.

### Bird voice

Each symbol is one of 8 chirps (3 bits), 40 ms long with 20 ms of silence after it: rising, falling, rising or falling in the low or high half of the slot, an arch, or a V. Chirps come in phrases of 6 with 150 ms pauses. Receivers compare each 40 ms window with all 8 chirp shapes (a matched filter).

### Finding a message

Every frame starts with a fixed pattern: 8 symbols for tones (after a 3-symbol lead-in), one 6-chirp phrase for bird. Receivers look for the pattern every 1/8 (tones) or 1/16 (bird) of a symbol, refine the timing to 0.5 ms, and confirm it before reading. A false start is thrown away by the header check below.

### Frame

| Part | Size |
|---|---|
| Header: length, protected by Reed–Solomon | 2 + 6 bytes |
| Packet and its CRC-32, in blocks of 48 bytes, each with 16 Reed–Solomon bytes | up to 4 KB |

Reed–Solomon fixes up to 8 wrong bytes in every block. The CRC catches anything it can't fix.

### Packet

| Part | Size |
|---|---|
| Type: bit 7 compressed, bit 6 encrypted, low bits say whether the next part is the id or the public key | 1 |
| Sender id (first 8 bytes of SHA-256 of the public key) or the public key itself | 8 or 32 |
| Message number | 4 |
| Content: compressed or plain payload, then the Ed25519 signature | n + 64 |
| Encryption tag, when encrypted | 16 |

The signature covers the sender id, the message number, whether the packet is encrypted, and the uncompressed payload. The JavaScript library includes the public key in every 5th message; receivers keep keys they have seen and hold on to up to 64 messages from unknown senders until the key arrives.

Receivers remember the last 8192 (sender, number) pairs and ignore repeats, so a message that arrives twice, directly and relayed, is handled once. Message numbers never go backwards: each new number is at least the current Unix time in seconds.

### Encryption

Encrypted packets use ChaCha20-Poly1305 with a 256-bit shared key. The nonce is the sender id followed by the message number, which is never reused, so no nonce is sent. The type, sender and number stay readable, because receivers need them to throw away duplicates, but they are covered by the encryption tag, so they can't be changed.

`SharedKey::from_passphrase` hashes the passphrase with SHA-256. A short passphrase can be guessed by anyone who records the sound, so use a long one or a random 32-byte key.

Open broadcasts skip the encryption. They are still signed.

**Against quantum computers:** the encryption is considered safe (a 256-bit key keeps about 128 bits of strength). The Ed25519 signatures are not: a large quantum computer could forge them. Post-quantum signatures are 666–7856 bytes, which would take minutes per message at these speeds.

### Compression

Payloads are compressed with a small LZ77 scheme that can start from a dictionary both ends share. Plain compression does almost nothing for 100-byte messages, but with a dictionary of the phrases an app uses, typical messages shrink to a quarter or less.

## How long a message takes

Every packet carries 93 bytes of overhead (signature, tag, header) when encrypted, 77 when open, plus a third for error correction.

| Message | Wave | Tones | Bird |
|---|---|---|---|
| About 25 bytes after compression | 6 s | 23 s | 41 s |
| About 120 bytes | 10 s | 40 s | 70 s |
| 1 KB | 48 s | 3 min | 5.5 min |

Decoding uses a few percent of one desktop CPU core.

### Why old and new side by side

Phone speaker to phone microphone across a room is a rough channel: speakers distort, your own speaker is far louder than anyone else, rooms echo, and nobody knows the frequency response. Steady tones only ask which tone is loudest, so they keep working when everything else fails. Wave is several times faster and handles echo and different sample rates in the tests, but phase is more fragile than loudness, so real rooms may favour tones. Try both.

## Development

```
cargo test --release
cargo run --release --example wav bird bird.wav
cargo run --release --example listen bird bird.wav "cricket demo"
```

`wav` writes a recording of three senders at once (one of them open, the others encrypted with "cricket demo"); `listen` decodes a recording.

## Thanks

Ideas from the Bell 103 and V.21 modems, IEEE 802.11a, DVB-S, FT8 and WSJT-X, ggwave, the Commodore 64 Datasette and the Kansas City standard. No code was copied from them.

## License

MIT
