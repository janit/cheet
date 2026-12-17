const PROGRESS_EVERY_BLOCKS = 12;

class CricketProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const settings = options.processorOptions;
    this.wasm = new WebAssembly.Instance(new WebAssembly.Module(settings.wasm), {}).exports;
    this.modem = this.wasm.cricket_modem_new(
      settings.voice,
      sampleRate,
      settings.low,
      settings.high,
      settings.tones,
      settings.guard,
      settings.wpm,
      settings.slot,
    );
    this.wasm.cricket_modem_set_volume(this.modem, settings.volume);
    this.buffer = this.wasm.cricket_alloc(128 * 4);
    this.reportedBusy = -1;
    this.reportedQueue = -1;
    this.port.onmessage = (event) => this.onMessage(event.data);
  }

  onMessage(message) {
    if (message.type === "sendText") {
      const pointer = this.wasm.cricket_alloc(message.text.length);
      new Uint8Array(this.wasm.memory.buffer, pointer, message.text.length).set(message.text);
      this.wasm.cricket_modem_send_text(this.modem, pointer, message.text.length);
      this.wasm.cricket_free(pointer, message.text.length);
    } else if (message.type === "send") {
      const pointer = this.wasm.cricket_alloc(message.packet.length);
      new Uint8Array(this.wasm.memory.buffer, pointer, message.packet.length).set(message.packet);
      this.wasm.cricket_modem_send(this.modem, pointer, message.packet.length);
      this.wasm.cricket_free(pointer, message.packet.length);
    } else if (message.type === "slot") {
      this.wasm.cricket_modem_set_slot(this.modem, message.slot);
    } else if (message.type === "volume") {
      this.wasm.cricket_modem_set_volume(this.modem, message.volume);
    }
  }

  process(inputs, outputs) {
    const input = inputs[0] && inputs[0][0];
    const output = outputs[0] && outputs[0][0];
    if (input) {
      new Float32Array(this.wasm.memory.buffer, this.buffer, input.length).set(input);
      if (this.wasm.cricket_modem_listen(this.modem, this.buffer, input.length) > 0) {
        this.forwardHeard();
      }
    }
    if (output) {
      const queued = this.wasm.cricket_modem_fill(this.modem, this.buffer, output.length);
      output.set(new Float32Array(this.wasm.memory.buffer, this.buffer, output.length));
      for (let channel = 1; channel < outputs[0].length; channel++) {
        outputs[0][channel].set(output);
      }
      const finished = this.wasm.cricket_modem_finished(this.modem);
      if (queued !== this.reportedQueue || finished !== this.reportedFinished) {
        this.reportedQueue = queued;
        this.reportedFinished = finished;
        this.port.postMessage({ type: "queue", frames: queued, finished });
      }
      this.blocks = (this.blocks || 0) + 1;
      if (queued > 0 && this.blocks % PROGRESS_EVERY_BLOCKS === 0) {
        this.reportProgress();
      }
    }
    const busy = this.wasm.cricket_modem_busy(this.modem);
    if (busy !== this.reportedBusy) {
      this.reportedBusy = busy;
      this.port.postMessage({ type: "busy", mask: busy });
    }
    return true;
  }

  reportProgress() {
    const length = this.wasm.cricket_modem_progress(this.modem);
    const text = String.fromCharCode(...new Uint8Array(this.wasm.memory.buffer, this.wasm.cricket_result(), length));
    const progress = JSON.parse(text);
    if (progress) {
      this.port.postMessage({ type: "progress", rate: sampleRate, ...progress });
    }
  }

  forwardHeard() {
    for (;;) {
      const length = this.wasm.cricket_modem_take(this.modem);
      if (length === 0) {
        return;
      }
      const bytes = new Uint8Array(this.wasm.memory.buffer, this.wasm.cricket_result(), length).slice();
      this.port.postMessage({ type: "heard", slot: bytes[0], kind: bytes[1], packet: bytes.slice(2) });
    }
  }
}

registerProcessor("cricket", CricketProcessor);
