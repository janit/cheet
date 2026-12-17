import { createCricket } from "../js/cricket.js";

const $ = (id) => document.getElementById(id);
const DEFAULTS = { tones: [2000, 3000], bird: [3000, 7000], wave: [1000, 6000], bass: [100, 300], ultrasonic: [17500, 19900] };
const SPEEDS = {
  wave: { air: 500, useful: 170, shortMessage: 6, clients: 6 },
  tones: { air: 62.5, useful: 42, shortMessage: 23, clients: 4 },
  bird: { air: 35, useful: 24, shortMessage: 41, clients: 4 },
  bass: { air: 15.6, useful: 6, shortMessage: 185, clients: 3 },
  drums: { air: 28, useful: 21, shortMessage: 52, clients: 1 },
  metal: { air: 20, useful: 13, shortMessage: 81, clients: 1 },
  didgeridoo: { air: 16.7, useful: 12, shortMessage: 87, clients: 2 },
  morse: { air: 8, useful: 5, shortMessage: 210, clients: 6 },
  gfunk: { air: 7, useful: 5, shortMessage: 203, clients: 2 },
  vocalese: { air: 12, useful: 9, shortMessage: 121, clients: 1 },
  ultrasonic: { air: 62.5, useful: 46, shortMessage: 23, clients: 8 },
  crickets: { air: 10, useful: 7, shortMessage: 145, clients: 4 },
};
const SIGNATURE_AND_HEADER_BYTES = 64 + 16 + 13;
const TONE_SETTINGS = new Set(["tones", "bass", "ultrasonic"]);
const GAP_SETTINGS = new Set(["tones", "wave", "bass", "ultrasonic"]);
const ADDRESS_FIELDS = { voice: "voice", passphrase: "passphrase", low: "low", high: "high", tones: "tones", gap: "guard", wpm: "wpm", volume: "volume" };
let cricket = null;
let keepFree = [];

function showDefaults() {
  const voice = $("voice").value;
  const band = DEFAULTS[voice];
  $("low").disabled = !band;
  $("high").disabled = !band;
  $("low").value = band ? band[0] : "";
  $("high").value = band ? band[1] : "";
  $("wpm-row").hidden = voice !== "morse";
  $("tones-row").hidden = !TONE_SETTINGS.has(voice);
  $("guard-row").hidden = !GAP_SETTINGS.has(voice);
  const base = SPEEDS[voice];
  const factor = voice === "morse" ? Number($("wpm").value || 20) / 20 : 1;
  const speed = {
    air: +(base.air * factor).toFixed(1),
    useful: +(base.useful * factor).toFixed(1),
    shortMessage: Math.round(base.shortMessage / factor),
    clients: base.clients,
  };
  $("voice-speed").innerHTML = "";
  const parts = [
    ["Expected speed: ", `${speed.air} bit/s`, " on the air, about "],
    ["", `${speed.useful} bit/s`, " of message after error correction. "],
    ["A short message takes about ", `${speed.shortMessage} s`, `. ${speed.clients} devices can sing at once in the default band.`],
  ];
  for (const [before, strong, after] of parts) {
    const bold = document.createElement("b");
    bold.textContent = strong;
    $("voice-speed").append(before, bold, after);
  }
}

$("voice").addEventListener("change", showDefaults);
$("wpm").addEventListener("input", showDefaults);
showDefaults();
readSettingsFromAddress();
writeSettingsToAddress();
$("settings").addEventListener("input", writeSettingsToAddress);
$("settings").addEventListener("change", writeSettingsToAddress);

function readSettingsFromAddress() {
  const params = new URLSearchParams(location.search);
  const voice = params.get("voice");
  if (voice && [...$("voice").options].some((option) => option.value === voice)) {
    $("voice").value = voice;
    showDefaults();
  }
  for (const [key, id] of Object.entries(ADDRESS_FIELDS)) {
    if (key !== "voice" && params.has(key)) {
      $(id).value = params.get(key);
    }
  }
  if (params.has("wpm")) {
    showDefaultsKeepingBand();
  }
  keepFree = (params.get("free") || "")
    .split(",")
    .map(Number)
    .filter((slot) => Number.isInteger(slot) && slot > 0);
}

function showDefaultsKeepingBand() {
  const [low, high] = [$("low").value, $("high").value];
  showDefaults();
  if (!$("low").disabled) {
    $("low").value = low;
    $("high").value = high;
  }
}

function writeSettingsToAddress() {
  const params = new URLSearchParams();
  params.set("voice", $("voice").value);
  params.set("passphrase", $("passphrase").value);
  if (!$("low").disabled) {
    params.set("low", $("low").value);
    params.set("high", $("high").value);
  }
  if (!$("tones-row").hidden) {
    params.set("tones", $("tones").value);
  }
  if (!$("guard-row").hidden) {
    params.set("gap", $("guard").value);
  }
  if (!$("wpm-row").hidden) {
    params.set("wpm", $("wpm").value);
  }
  params.set("volume", $("volume").value);
  if (keepFree.length > 0) {
    params.set("free", keepFree.join(","));
  }
  const address = `${location.origin}${location.pathname}?${params}`;
  history.replaceState(null, "", address);
  $("share-link").href = address;
  $("share-link").textContent = address;
  if (typeof globalThis.qrcode === "function") {
    const code = globalThis.qrcode(0, "M");
    code.addData(address);
    code.make();
    $("qr").innerHTML = code.createSvgTag({ cellSize: 4, margin: 2, scalable: true, alt: "QR code of this page with the same settings" });
  }
}

$("start").addEventListener("click", async () => {
  $("start").disabled = true;
  $("start").textContent = "Joining…";
  $("start").classList.add("joining");
  $("settings").disabled = true;
  try {
    cricket = await createCricket({
      voice: $("voice").value,
      band: DEFAULTS[$("voice").value] ? [Number($("low").value), Number($("high").value)] : undefined,
      wpm: Number($("wpm").value || 20),
      tonesPerSlot: TONE_SETTINGS.has($("voice").value) ? Number($("tones").value) : undefined,
      guard: GAP_SETTINGS.has($("voice").value) ? Number($("guard").value) : undefined,
      volume: Number($("volume").value),
      passphrase: $("passphrase").value,
      keepFree: keepFree.map((slot) => slot - 1),
      wasmUrl: new URL("../js/cricket.wasm", import.meta.url),
      workletUrl: new URL("../js/cricket-worklet.js", import.meta.url),
      onStatus: showStatus,
      onMessage: showMessage,
      onProgress: showProgress,
    });
    $("me").textContent = cricket.encrypts
      ? `You are ${cricket.id}. Messages are encrypted with the passphrase unless you send openly.`
      : `You are ${cricket.id}. No passphrase: everything you send is open, and you only hear open messages.`;
    $("open").checked = !cricket.encrypts;
    $("open").disabled = !cricket.encrypts;
    $("text").disabled = false;
    $("send").disabled = false;
    $("me").classList.remove("muted");
    $("start").classList.replace("joining", "joined");
    $("start").textContent = "Joined ✓";
    $("joined").classList.remove("waiting");
    $("slots-card").classList.remove("waiting");
    drawSlots();
    estimate();
  } catch (error) {
    say(`Could not join: ${error.message}`);
    $("start").disabled = false;
    $("start").classList.remove("joining");
    $("start").textContent = "Join the crickets";
    $("settings").disabled = false;
  }
});

function say(text) {
  $("status").textContent = text;
}

$("text").addEventListener("input", estimate);

$("send-form").addEventListener("submit", (event) => {
  event.preventDefault();
  if (sendsPlainMorse()) {
    const sent = cricket.sendPlainText($("text").value);
    say(`Sending plain morse that anyone can read: about ${sent.seconds.toFixed(1)} s.`);
    return;
  }
  const sent = cricket.send($("text").value, { open: $("open").checked });
  const how = sent.encrypted ? "encrypted" : "open for anyone";
  say(`Sending message ${sent.seq} (${how}): ${sent.bytes} bytes, about ${sent.seconds.toFixed(1)} s.`);
});

$("open").addEventListener("change", estimate);

function sendsPlainMorse() {
  return cricket && cricket.canSendPlainText && $("open").checked;
}

function estimate() {
  if (!cricket) {
    return;
  }
  if (sendsPlainMorse()) {
    const seconds = cricket.core.secondsForText(cricket.settings, $("text").value);
    $("estimate").textContent = seconds >= 0
      ? `About ${seconds.toFixed(1)} s of plain morse: anyone can read it, even by ear, but it is not signed.`
      : "Nothing here can be sent as morse.";
    return;
  }
  const bytes = new TextEncoder().encode($("text").value).length + SIGNATURE_AND_HEADER_BYTES;
  $("estimate").textContent = `At most ${cricket.secondsFor(bytes).toFixed(1)} s of sound, signed and encrypted.`;
}

function showStatus(update) {
  if (update.text) {
    say(update.text);
  }
  if (update.refused === "wrong-key" || update.refused === "no-key") {
    say(`Heard an encrypted message in slot ${update.slot + 1}, but it needs a different passphrase.`);
  }
  if (update.sending !== undefined) {
    $("send").textContent = update.sending > 0 ? `Sending (${update.sending} waiting)…` : "Send";
  }
  drawSlots();
}

function drawSlots() {
  if (!cricket) {
    return;
  }
  $("slots").replaceChildren(
    ...cricket.slots.map(([from, to], slot) => {
      const item = document.createElement("li");
      item.textContent = `${slot + 1}: ${Math.round(from)}–${Math.round(to)} Hz`;
      if (slot === cricket.slot) {
        item.className = "mine";
      } else if (cricket.busy & (1 << slot)) {
        item.className = "busy";
      }
      return item;
    }),
  );
}

function showMessage(message) {
  const list = $("heard");
  if (list.querySelector(".muted")) {
    list.replaceChildren();
  }
  const item = document.createElement("li");
  const text = document.createElement("span");
  text.textContent = message.text;
  const from = document.createElement("small");
  if (message.plain) {
    const check = message.hashMatches ? "hash matches" : "garbled: the hash does not match, some letters may be wrong";
    from.textContent = `plain morse in slot ${message.slot + 1}, ${check}, not signed: anyone could have sent it`;
  } else {
    const how = message.encrypted ? "decrypted and signature checked" : "open broadcast, signature checked";
    from.textContent = `from ${message.sender}, message ${message.seq}, slot ${message.slot + 1}, ${how}`;
  }
  item.append(text, from);
  list.prepend(item);
}

const VISIBLE_CHARACTERS = 40;
let shownSeq = null;
let doneTimer = null;

function showProgress(progress) {
  if (progress.relay) {
    return;
  }
  if (progress.phase === "waiting" && shownSeq !== null && cricket.queuedFrames > 0) {
    return;
  }
  clearTimeout(doneTimer);
  shownSeq = progress.seq;
  const meter = $("meter");
  const text = new TextDecoder().decode(progress.payload);
  meter.className = `meter ${progress.phase}`;
  $("meter-fill").style.width = `${Math.round(progress.fraction * 100)}%`;
  meter.setAttribute("aria-valuenow", String(Math.round(progress.fraction * 100)));
  const label = $("meter-text");
  if (progress.phase === "waiting") {
    label.textContent = "initializing…";
  } else if (progress.phase === "handshake") {
    label.textContent = "handshake…";
  } else if (progress.phase === "sending") {
    const characters = [...text];
    const shown = Math.max(1, Math.round(progress.dataFraction * characters.length));
    const latest = document.createElement("span");
    latest.className = "latest";
    latest.textContent = characters[shown - 1] || "";
    const earlier = characters.slice(Math.max(0, shown - VISIBLE_CHARACTERS), shown - 1).join("");
    label.replaceChildren(shown > VISIBLE_CHARACTERS ? `…${earlier}` : earlier, latest);
  } else {
    label.textContent = "sent ✓";
    doneTimer = setTimeout(() => {
      if (cricket.queuedFrames === 0) {
        meter.className = "meter";
        $("meter-fill").style.width = "0%";
        label.textContent = "idle";
        shownSeq = null;
      }
    }, 2500);
  }
}
