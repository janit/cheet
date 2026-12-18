const VOICES = { tones: 0, bird: 1, wave: 2, bass: 3, drums: 4, didgeridoo: 5, metal: 6, morse: 7, gfunk: 8, vocalese: 9, ultrasonic: 10, crickets: 11 };
const DEFAULT_BANDS = { tones: [2000, 3000], bird: [3000, 7000], wave: [1000, 6000], bass: [100, 300], drums: [0, 0], didgeridoo: [0, 0], metal: [0, 0], morse: [0, 0], gfunk: [0, 0], vocalese: [0, 0], ultrasonic: [17500, 19900], crickets: [0, 0] };
const DEFAULT_TONES = { tones: 4, bird: 16, wave: 16, bass: 4, drums: 8, didgeridoo: 8, metal: 4, morse: 2, gfunk: 8, vocalese: 8, ultrasonic: 4, crickets: 8 };
const LISTEN_BEFORE_CHOOSING_MS = 2000;
const KEY_EVERY_MESSAGES = 5;
const RESUME_WAIT_MS = 1000;

export async function createCricket(options = {}) {
  const voiceName = options.voice || "tones";
  if (!(voiceName in VOICES)) {
    throw new Error(`unknown voice ${voiceName}: use one of ${Object.keys(VOICES).join(", ")}`);
  }
  const [low, high] = options.band || DEFAULT_BANDS[voiceName];
  const settings = {
    voice: VOICES[voiceName],
    low,
    high,
    tones: options.tonesPerSlot || DEFAULT_TONES[voiceName],
    guard: options.guard ?? 2,
    volume: options.volume ?? 0.5,
    wpm: options.wpm ?? 20,
  };
  if (!navigator.mediaDevices?.getUserMedia) {
    throw new Error("this browser gives pages no microphone: open the page over HTTPS, in Safari or Chrome rather than inside another app");
  }
  // iPhones only start sound from the tap itself, so the context comes before anything is awaited.
  setAudioSession("play-and-record");
  const context = new AudioContext({ latencyHint: "interactive" });
  context.resume().catch(() => {});
  const opened = { context, stream: null };
  try {
    return await join(options, settings, opened);
  } catch (error) {
    opened.stream?.getTracks().forEach((track) => track.stop());
    await context.close().catch(() => {});
    setAudioSession("auto");
    throw error;
  }
}

async function join(options, settings, opened) {
  const { context } = opened;
  const wasmUrl = options.wasmUrl || new URL("./cricket.wasm", import.meta.url);
  const workletUrl = options.workletUrl || new URL("./cricket-worklet.js", import.meta.url);
  const storage = options.storage || globalThis.localStorage;
  const prefix = options.storageKey || "cricket";
  const wasmBytes = await (await fetch(wasmUrl)).arrayBuffer();
  const { instance } = await WebAssembly.instantiate(wasmBytes, {});
  const core = new Core(instance.exports);

  const plan = core.plan(settings);
  if (!plan.ok) {
    throw new Error(plan.error);
  }
  const dictionary = typeof options.dictionary === "string" ? new TextEncoder().encode(options.dictionary) : options.dictionary || new Uint8Array();
  const sharedKey = sharedKeyFrom(core, options);
  const identity = core.identity(loadSeed(storage, prefix));
  const inbox = core.inbox(sharedKey, dictionary);
  for (const key of options.knownKeys || []) {
    core.learnKey(inbox, key);
  }

  await context.audioWorklet.addModule(workletUrl);
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: 1 },
  });
  opened.stream = stream;
  const microphone = context.createMediaStreamSource(stream);
  const keepFree = (options.keepFree || []).reduce((mask, slot) => mask | (1 << slot), 0);
  const preferred = core.freeSlot(settings, identity.idBytes, keepFree);
  const node = new AudioWorkletNode(context, "cricket", {
    numberOfInputs: 1,
    numberOfOutputs: 1,
    outputChannelCount: [2],
    processorOptions: { ...settings, slot: Math.max(preferred, 0), wasm: wasmBytes },
  });
  microphone.connect(node);
  node.connect(context.destination);
  await Promise.race([context.resume(), new Promise((resolve) => setTimeout(resolve, RESUME_WAIT_MS))]);

  const cricket = new Cricket({ core, identity, inbox, sharedKey, dictionary, settings, plan, node, context, stream, storage, prefix, options, keepFree });
  node.port.onmessage = (event) => cricket.onWorklet(event.data);
  cricket.keepAwake();
  await cricket.chooseSlot();
  return cricket;
}

function setAudioSession(type) {
  if (navigator.audioSession) {
    navigator.audioSession.type = type;
  }
}

class Cricket {
  constructor(parts) {
    Object.assign(this, parts);
    this.id = parts.identity.id;
    this.publicKey = parts.identity.key;
    this.slot = null;
    this.busy = 0;
    this.queuedFrames = 0;
    this.sentSinceKey = KEY_EVERY_MESSAGES;
    this.listeners = { message: [], status: [], progress: [] };
    this.outgoing = [];
    this.finished = 0;
    if (parts.options.onProgress) {
      this.listeners.progress.push(parts.options.onProgress);
    }
    if (parts.options.onMessage) {
      this.listeners.message.push(parts.options.onMessage);
    }
    if (parts.options.onStatus) {
      this.listeners.status.push(parts.options.onStatus);
    }
  }

  on(event, listener) {
    this.listeners[event].push(listener);
  }

  get slots() {
    return this.plan.slots;
  }

  async chooseSlot() {
    this.status(`Listening for ${LISTEN_BEFORE_CHOOSING_MS / 1000} s before choosing a slot…`);
    await new Promise((resolve) => setTimeout(resolve, LISTEN_BEFORE_CHOOSING_MS));
    const slot = this.core.freeSlot(this.settings, this.identity.idBytes, this.busy | this.keepFree);
    const quiet = this.core.freeSlot(this.settings, this.identity.idBytes, this.keepFree);
    this.slot = slot >= 0 ? slot : quiet >= 0 ? quiet : this.core.freeSlot(this.settings, this.identity.idBytes, 0);
    this.node.port.postMessage({ type: "slot", slot: this.slot });
    const [from, to] = this.plan.slots[this.slot];
    this.status(`Singing in slot ${this.slot + 1} of ${this.plan.slots.length}: ${Math.round(from)}–${Math.round(to)} Hz.`);
  }

  get encrypts() {
    return this.sharedKey !== null;
  }

  get canSendPlainText() {
    return this.core.secondsForText(this.settings, "E") >= 0;
  }

  sendPlainText(text) {
    const seconds = this.core.secondsForText(this.settings, text);
    if (seconds < 0) {
      throw new Error("this voice cannot send plain text, or the text has nothing it can send");
    }
    const bytes = new TextEncoder().encode(text);
    const outgoing = { seq: null, payload: bytes, seconds, relay: false, plain: true };
    this.outgoing.push(outgoing);
    this.node.port.postMessage({ type: "sendText", text: bytes });
    this.emit("progress", { ...outgoing, phase: "waiting", fraction: 0, dataFraction: 0 });
    return { seq: null, bytes: bytes.length, seconds, encrypted: false, plain: true };
  }

  send(payload, { open = false } = {}) {
    const bytes = typeof payload === "string" ? new TextEncoder().encode(payload) : payload;
    const seq = nextSeq(this.storage, this.prefix);
    const includeKey = this.sentSinceKey >= KEY_EVERY_MESSAGES;
    this.sentSinceKey = includeKey ? 1 : this.sentSinceKey + 1;
    const key = open ? null : this.sharedKey;
    const packet = this.core.seal(this.identity, key, seq, bytes, this.dictionary, includeKey);
    this.core.markSeen(this.inbox, this.identity.idBytes, seq);
    const seconds = this.secondsFor(packet.length);
    const outgoing = { seq, payload: bytes, seconds, relay: false };
    this.track(outgoing, packet);
    return { seq, bytes: packet.length, seconds, encrypted: key !== null };
  }

  relay(packet) {
    this.track({ seq: null, payload: new Uint8Array(), seconds: this.secondsFor(packet.length), relay: true }, packet);
  }

  track(outgoing, packet) {
    this.outgoing.push(outgoing);
    this.node.port.postMessage({ type: "send", packet });
    this.emit("progress", { ...outgoing, phase: "waiting", fraction: 0, dataFraction: 0 });
  }

  secondsFor(packetBytes) {
    return this.core.secondsFor(this.settings, packetBytes);
  }

  setVolume(volume) {
    this.node.port.postMessage({ type: "volume", volume });
  }

  // A call, the lock screen or another app can stop the sound; start it again when the page is back.
  keepAwake() {
    this.wake = () => {
      if (document.visibilityState === "visible" && this.context.state !== "running" && this.context.state !== "closed") {
        this.context.resume().catch(() => {});
      }
    };
    document.addEventListener("visibilitychange", this.wake);
    document.addEventListener("click", this.wake);
  }

  async stop() {
    document.removeEventListener("visibilitychange", this.wake);
    document.removeEventListener("click", this.wake);
    this.stream.getTracks().forEach((track) => track.stop());
    this.node.disconnect();
    await this.context.close();
    setAudioSession("auto");
  }

  onWorklet(message) {
    if (message.type === "busy") {
      this.busy = message.mask;
      this.emit("status", { busy: message.mask });
    } else if (message.type === "queue") {
      this.queuedFrames = message.frames;
      this.emit("status", { sending: message.frames });
      while (this.finished < message.finished && this.finished < this.outgoing.length) {
        const outgoing = this.outgoing[this.finished];
        this.finished++;
        this.emit("progress", { ...outgoing, phase: "done", fraction: 1, dataFraction: 1 });
      }
    } else if (message.type === "progress") {
      const outgoing = this.outgoing[message.frame - 1];
      if (outgoing) {
        const handshake = message.position < message.dataStart;
        const dataFraction = handshake ? 0 : Math.min(1, (message.position - message.dataStart) / Math.max(1, message.end - message.dataStart));
        this.emit("progress", {
          ...outgoing,
          phase: handshake ? "handshake" : "sending",
          fraction: Math.min(1, message.position / message.end),
          dataFraction,
          secondsLeft: Math.max(0, (message.end - message.position) / message.rate),
        });
      }
    } else if (message.type === "heard" && (message.kind === 1 || message.kind === 2)) {
      this.emit("message", {
        sender: null,
        seq: null,
        encrypted: false,
        plain: true,
        hashMatches: message.kind === 1,
        payload: message.packet,
        text: new TextDecoder().decode(message.packet),
        packet: message.packet,
        slot: message.slot,
      });
    } else if (message.type === "heard") {
      for (const result of this.core.open(this.inbox, message.packet)) {
        if (!result.ok) {
          this.emit("status", { refused: result.reason, slot: message.slot });
          continue;
        }
        const payload = fromHex(result.payload);
        this.emit("message", {
          sender: result.sender,
          seq: result.seq,
          encrypted: result.encrypted,
          payload,
          text: new TextDecoder().decode(payload),
          packet: fromHex(result.packet),
          slot: message.slot,
        });
      }
    }
  }

  status(text) {
    this.emit("status", { text });
  }

  emit(event, value) {
    for (const listener of this.listeners[event]) {
      listener(value);
    }
  }
}

class Core {
  constructor(exports) {
    this.w = exports;
  }

  result(length) {
    return new Uint8Array(this.w.memory.buffer, this.w.cricket_result(), length).slice();
  }

  json(length) {
    return JSON.parse(new TextDecoder().decode(this.result(length)));
  }

  withBytes(bytes, work) {
    const length = bytes.length;
    const pointer = this.w.cricket_alloc(length);
    new Uint8Array(this.w.memory.buffer, pointer, length).set(bytes);
    try {
      return work(pointer, length);
    } finally {
      this.w.cricket_free(pointer, length);
    }
  }

  plan(s) {
    return this.json(this.w.cricket_plan(s.voice, s.low, s.high, s.tones, s.guard, s.wpm));
  }

  identity(seed) {
    const handle = this.withBytes(seed, (pointer) => this.w.cricket_identity_new(pointer));
    const described = this.json(this.w.cricket_identity_describe(handle));
    return { handle, id: described.id, key: described.key, idBytes: fromHex(described.id) };
  }

  inbox(sharedKey, dictionary) {
    return this.withBytes(sharedKey || new Uint8Array(32), (key) =>
      this.withBytes(dictionary, (pointer, length) => this.w.cricket_inbox_new(key, sharedKey ? 1 : 0, pointer, length)),
    );
  }

  keyFromPassphrase(passphrase) {
    const length = this.withBytes(new TextEncoder().encode(passphrase), (pointer, size) => this.w.cricket_key_from_passphrase(pointer, size));
    return this.result(length);
  }

  learnKey(inbox, keyHex) {
    return this.withBytes(fromHex(keyHex), (pointer) => this.w.cricket_inbox_learn(inbox, pointer));
  }

  markSeen(inbox, sender, seq) {
    this.withBytes(sender, (pointer) => this.w.cricket_inbox_mark_seen(inbox, pointer, seq));
  }

  seal(identity, sharedKey, seq, payload, dictionary, includeKey) {
    const length = this.withBytes(sharedKey || new Uint8Array(32), (k) =>
      this.withBytes(payload, (p, pl) =>
        this.withBytes(dictionary, (d, dl) => this.w.cricket_seal(identity.handle, k, sharedKey ? 1 : 0, seq, p, pl, d, dl, includeKey ? 1 : 0)),
      ),
    );
    return this.result(length);
  }

  open(inbox, packet) {
    return this.json(this.withBytes(packet, (pointer, length) => this.w.cricket_inbox_open(inbox, pointer, length)));
  }

  freeSlot(s, idBytes, busy) {
    return this.withBytes(idBytes, (pointer) => this.w.cricket_preferred_slot(s.voice, s.low, s.high, s.tones, s.guard, s.wpm, pointer, busy));
  }

  secondsFor(s, packetBytes) {
    return this.w.cricket_seconds_for(s.voice, s.low, s.high, s.tones, s.guard, s.wpm, packetBytes);
  }

  secondsForText(s, text) {
    return this.withBytes(new TextEncoder().encode(text), (pointer, length) =>
      this.w.cricket_seconds_for_text(s.voice, s.low, s.high, s.tones, s.guard, s.wpm, pointer, length),
    );
  }
}

function sharedKeyFrom(core, options) {
  if (options.key instanceof Uint8Array && options.key.length === 32) {
    return options.key;
  }
  if (typeof options.passphrase === "string" && options.passphrase.length > 0) {
    return core.keyFromPassphrase(options.passphrase);
  }
  if (options.key !== undefined) {
    throw new Error("a cricket key must be 32 bytes");
  }
  return null;
}

function loadSeed(storage, prefix) {
  const saved = storage?.getItem(`${prefix}-seed`);
  if (saved && /^[0-9a-f]{64}$/.test(saved)) {
    return fromHex(saved);
  }
  const seed = crypto.getRandomValues(new Uint8Array(32));
  storage?.setItem(`${prefix}-seed`, toHex(seed));
  return seed;
}

function nextSeq(storage, prefix) {
  const last = Number(storage?.getItem(`${prefix}-seq`) || 0);
  const seq = Math.max(last + 1, Math.floor(Date.now() / 1000)) >>> 0;
  storage?.setItem(`${prefix}-seq`, String(seq));
  return seq;
}

export function toHex(bytes) {
  return [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
}

export function fromHex(text) {
  const bytes = new Uint8Array(text.length / 2);
  for (let i = 0; i < bytes.length; i++) {
    bytes[i] = parseInt(text.slice(i * 2, i * 2 + 2), 16);
  }
  return bytes;
}
