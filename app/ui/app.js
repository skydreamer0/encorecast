"use strict";
const $ = (id) => document.getElementById(id);
const tauri = window.__TAURI__;
const cli = (...args) => tauri.core.invoke("cli", { args });

// 指令列的做法文字是寫給 AI 與終端機的；面板改用看得到的按鈕說明。
const FIX = {
  device_not_found: tr("Make sure the speaker is on, or add its IP under “Where to play”."),
  device_unreachable: tr("Make sure the speaker is on and on the same network as this computer."),
  engine_missing: tr("This version needs swyh-rs to be installed first."),
  playback_stalled: tr("In Settings, press “No sound?” to see what is wrong."),
  taken_over: tr("To take it back, press play again."),
  source_not_found: tr("Pick another sound source in Settings."),
  internal: tr("Press play again."),
};
// 其餘的看裡面提到哪個指令；指令在每種語言都一樣。
const COMMANDS = [
  ["--source", tr("This is the Windows default output. In Settings, pick a sound source with nothing plugged in.")],
  ["`encorecast volume", tr("Turn up the speaker volume.")],
  ["`encorecast stop`", tr("Stop, then press play to try each format again.")],
  ["`encorecast doctor`", tr("In Settings, press “No sound?” to see what is wrong.")],
  ["`encorecast start`", tr("Press play again.")],
];
const plain = (s) => COMMANDS.find(([c]) => (s || "").includes(c))?.[1] || s || "";
const short = (n) => n.replace(/ \(.*\)$/, "") || n;
const icon = (id, small) => {
  const NS = "http://www.w3.org/2000/svg", s = document.createElementNS(NS, "svg"), u = document.createElementNS(NS, "use");
  u.setAttribute("href", `#i-${id}`);
  s.setAttribute("aria-hidden", "true");
  if (small) s.setAttribute("class", "small");
  s.append(u);
  return s;
};

let status = { phase: "", running: false }, music = { open: false, playing: false };
let starting = false, stopping = false, shown = true, polling = false;
let buffer = 0, buffering = false, auto = null;
let devices = [], sources = [], outputs = [], device = "", source = "", level = null, setting = false, volumeTimer;

function problem(error) {
  $("problem").hidden = !error;
  if (error) {
    $("problem-what").textContent = error.message;
    $("problem-fix").textContent = FIX[error.code] || plain(error.fix);
  }
}

let mains = [];
const paintLevel = () => mains.forEach((m) => { if (!m.held) m.show(level); });
function mainVolume(input, out) {
  const m = volume(input, out, (v) => {
    level = v;
    edits++;
    paintLevel();
    setting = true;
    clearTimeout(volumeTimer);
    volumeTimer = setTimeout(async () => {
      const r = await cli("volume", String(level), "--device", device);
      setting = false;
      if (!r.ok) problem(r.error);
    }, 150);
  });
  m.input = input;
  mains = [...mains.filter((x) => x.input.isConnected), m];
  m.show(level);
}
let edits = 0;
async function loadVolume(keep) {
  const id = device, was = edits;
  const r = id ? await cli("volume", "--device", id) : { ok: false };
  // 讀的途中換了音響或動過滑桿，這次的結果就過時了。
  if (setting || id !== device || was !== edits || mains.some((m) => m.held)) return;
  // 偶爾沒回應時留著原本的數字，滑桿才不會閃。
  if (!r.ok && keep) return;
  level = r.ok ? r.data.volume : null;
  paintLevel();
}
// 快捷鍵、手機或音響本身也會改音量，面板開著時跟著看。
let watching = false;
async function watchVolume() {
  if (watching) return;
  watching = true;
  try { await loadVolume(true); } finally { watching = false; }
}

// 只在播放中、真的量到不穩時才提醒。
function netText() {
  if (!status.running || status.phase === "starting") return ["", ""];
  if (status.network === "computer") return [tr("Computer network unstable"), tr("The connection from the computer to the router is unstable, so a longer buffer helps little. Use a network cable, or restart the router.")];
  if (status.network === "speaker") return [tr("Speaker Wi-Fi unstable"), buffer < 5 ? tr("The speaker's Wi-Fi is unstable right now. “Steadier” should help.") : tr("The speaker's Wi-Fi is unstable right now. Move it closer to the router.")];
  return ["", ""];
}

function render() {
  $("weak").hidden = !netText()[0] || !$("problem").hidden;
  $("weak-what").textContent = netText()[0];
  const phase = stopping ? "stopping" : starting ? "starting" : status.phase;
  let text = { starting: tr("Connecting, up to a minute"), stopping: tr("Stopping"), reconnecting: tr("Reconnecting"), failed: tr("Interrupted") }[phase] || tr("Not connected");
  if (phase === "playing") {
    text = !status.source_silent ? tr("Playing") : music.playing ? tr("No music arriving; check the source") : tr("Connected");
    const left = sleepText();
    if (left) text = tr("{state}, {rest}", { state: text, rest: left });
  }
  $("state").textContent = text;
  $("name").textContent = devices.find((d) => d.id === device)?.name || (devices.length ? tr("Choose a speaker") : tr("No speaker yet"));
  $("open-where").classList.toggle("live", phase === "playing");
  $("title").textContent = music.title || tr("No music yet");
  $("artist").textContent = music.title ? music.artist || "" : tr("Press play to open Spotify");
  const busy = ["starting", "stopping"].includes(phase), on = status.running && music.playing;
  const b = $("toggle"), say = starting ? tr("Cancel") : on ? tr("Pause") : tr("Play");
  b.querySelector("use").setAttribute("href", starting ? "#i-stop" : on ? "#i-pause" : "#i-play");
  b.setAttribute("aria-label", say);
  b.title = say;
  b.setAttribute("aria-busy", busy);
  b.disabled = stopping || acting || (!status.running && !starting && !device);
  $("prev").disabled = acting || !music.can_previous;
  $("next").disabled = acting || !music.can_next;
  $("stop").hidden = !status.running && !starting;
  $("stop").disabled = stopping;
  $("source-name").textContent = short(source);
  paintSleep();
}

// 歌名每兩秒看一次；換歌才重新讀封面。Spotify 會先換歌名、晚一點才換封面，所以多讀一次。
let coverKey = null, coverAgain = 0;
async function loadMusic() {
  const r = await cli("music", "status");
  if (!r.ok) return;
  music = r.data;
  const key = music.title ? [music.title, music.artist, music.album].join("\n") : "";
  if (key !== coverKey) { coverKey = key; coverAgain = 2; }
  if (!coverAgain) return;
  coverAgain--;
  if (!key) { coverAgain = 0; return void ($("cover").hidden = true); }
  const c = await cli("music", "status", "--cover");
  if (key !== coverKey) return;
  const src = c.ok && c.data.title === music.title ? c.data.cover : null;
  if (src && $("cover").src !== src) $("cover").src = src;
  $("cover").hidden = !src;
}
async function poll() {
  if (polling) return;
  polling = true;
  try {
    const [r] = await Promise.all([cli("status"), loadMusic()]);
    if (r.ok) {
      const before = status.phase;
      status = r.data;
      if (status.phase === "failed" && before !== "failed" && !starting) problem(status.error);
      if (status.phase === "playing" && before && before !== "playing") problem(null);
    } else problem(r.error);
    render();
  } finally { polling = false; }
}

async function start() {
  problem(null);
  starting = true;
  render();
  const r = await cli("start", "--device", device, "--source", source);
  const cancelled = !starting;
  starting = false;
  await poll();
  if (!r.ok && !cancelled) problem(r.error);
  return r.ok && !cancelled;
}
async function stop() {
  starting = false;
  stopping = true;
  render();
  const r = await cli("stop");
  stopping = false;
  problem(r.ok ? null : r.error);
  await poll();
}
let acting = false;
async function act(what) {
  acting = true;
  render();
  const r = await cli("music", what);
  acting = false;
  if (r.ok) problem(null); else problem(r.error);
  await poll();
}
$("prev").onclick = () => act("previous");
$("next").onclick = () => act("next");
$("toggle").onclick = async () => {
  if (starting) return stop();
  if (status.running) return act(music.playing ? "pause" : "play");
  if ((await start()) && !music.playing) act("play");
};

function row(tag, name, sub, symbol) {
  const b = document.createElement(tag), t = document.createElement("span");
  b.className = tag === "button" ? "row" : "item row";
  if (tag === "button") b.type = "button";
  t.textContent = name;
  if (sub) { const s = document.createElement("small"); s.textContent = sub; t.append(s); }
  if (symbol) b.append(icon(symbol));
  b.append(t);
  return b;
}
function pick(name, sub, chosen, symbol, onPick) {
  const b = row("button", name, sub, symbol);
  b.setAttribute("aria-pressed", chosen);
  if (chosen) b.append(icon("check"));
  b.onclick = () => { if (!chosen) onPick(); };
  return b;
}
function slider(label) {
  const l = document.createElement("div"), i = document.createElement("input"), o = document.createElement("output");
  l.className = "vol item-vol";
  Object.assign(i, { type: "range", min: 0, max: 100, step: 1 });
  i.setAttribute("aria-label", label);
  l.append(i, o);
  return [l, i, o];
}

// 播放中換音響或來源，直接切過去。
function lists() {
  $("devices").replaceChildren(...devices.flatMap((d) => {
    const mine = d.id === device;
    const sub = !d.online ? tr("Not responding") : mine && status.phase === "playing" ? tr("Playing") : "";
    const b = pick(d.name, sub, mine, "speaker", () => { device = d.id; level = null; lists(); render(); loadVolume(); if (status.running) start().then(lists); });
    if (!mine) return [b];
    const [l, i, o] = slider(tr("{name} volume", { name: d.name }));
    queueMicrotask(() => mainVolume(i, o));
    return [b, l];
  }));
  $("sources").replaceChildren(...sources.map((s) =>
    pick(s.name, s.windows_default ? tr("The computer's current output") : "", s.name === source, "", () => { source = s.name; lists(); render(); if (status.running) start().then(loadOutputs); })));
  const s = sources.find((x) => x.name === source);
  $("source-note").textContent = s?.windows_default ? tr("This is the computer's current output, so the computer and the speaker both make sound.") : s ? tr("Set the output of Spotify or your player to this one too.") : "";
}
async function loadLists() {
  const [d, s] = await Promise.all([cli("devices"), cli("sources")]);
  if (d.ok) {
    devices = d.data.devices;
    if (!devices.some((x) => x.id === device)) device = d.data.default || devices[0]?.id || "";
  } else problem(d.error);
  if (s.ok) {
    sources = s.data.sources;
    if (!sources.some((x) => x.name === source)) source = (sources.find((x) => x.selected) || sources.find((x) => x.windows_default))?.name || "";
  } else problem(s.error);
  lists();
  render();
  await loadVolume();
}

// 同時播放：改了立即生效，不會中斷音響。不能用的輸出不列出來。
async function loadOutputs() {
  const r = await cli("output", "list");
  $("where-error").textContent = r.ok ? "" : r.error.message;
  if (!r.ok) return;
  outputs = r.data.outputs;
  $("also").replaceChildren(...outputs.filter((o) => o.on || (o.connected && !o.blocked)).flatMap(alsoRow));
  const picked = $("mic").value || r.data.mic, on = outputs.filter((o) => o.on);
  $("mic").replaceChildren(new Option(tr("Choose one"), ""), ...r.data.mics.map((m) => new Option(m, m, false, m === picked)));
  $("outputs").replaceChildren(...on.map(outputForm));
  $("mic-row").hidden = !on.length;
  $("sync-empty").hidden = !!on.length;
}
function alsoRow(o) {
  const sub = !o.on ? "" : o.blocked || (!o.connected ? tr("Disconnected") : o.status === "failed" ? tr("Failed; will try again") : o.realign ? tr("Needs aligning again") : tr("Playing along"));
  const l = row("label", short(o.name), sub, "screen"), c = document.createElement("input");
  Object.assign(c, { type: "checkbox", className: "switch", checked: o.on });
  c.setAttribute("role", "switch");
  l.append(c);
  const set = async (...a) => {
    const r = await cli("output", "set", o.id, ...a);
    $("where-error").textContent = r.ok ? "" : r.error.message;
    return r.ok;
  };
  c.onchange = async () => { if (await set("--state", c.checked ? "on" : "off")) loadOutputs(); else c.checked = !c.checked; };
  if (!o.on) return [l];
  const [v, i, out] = slider(tr("{name} volume", { name: short(o.name) }));
  let t;
  volume(i, out, (n) => { clearTimeout(t); t = setTimeout(() => set("--volume", String(n)), 120); }).show(o.volume);
  return [l, v];
}

// 錄音約 35 秒：先聽音響，再換這個輸出出聲。
let aligning = false;
async function align(o, button) {
  const say = (t) => ($("output-error").textContent = t);
  if (!status.running || status.source_silent) return say(tr("Play music on the speaker first, then align."));
  if (!$("mic").value) { say(tr("Choose a microphone first.")); return $("mic").focus(); }
  aligning = true;
  say("");
  const lock = [...$("sync").querySelectorAll("input, select, button:not(.back)")].filter((x) => !x.disabled);
  lock.forEach((x) => (x.disabled = true));
  button.textContent = tr("Listening to the speaker, about 25 s");
  const next = setTimeout(() => (button.textContent = tr("Now playing on this output, about 12 s")), 24000);
  const r = await cli("output", "align", o.id, "--mic", $("mic").value);
  clearTimeout(next);
  aligning = false;
  lock.forEach((x) => (x.disabled = false));
  await loadOutputs();
  if (!r.ok) return say(tr("{what}. {fix}.", { what: r.error.message, fix: r.error.fix }));
  const b = [...$("outputs").children].find((x) => x.dataset.id === o.id)?.querySelector(".align");
  if (b) b.textContent = tr("Aligned, delay {n} s", { n: (r.data.output.delay_ms / 1000).toFixed(2) });
}
function outputForm(o) {
  const more = document.createElement("section"), h = document.createElement("h3");
  more.className = "tune";
  more.dataset.id = o.id;
  h.textContent = short(o.name);
  more.append(h);
  if (o.realign) { const p = document.createElement("p"); p.className = "note bad"; p.textContent = tr("The speaker dropped out, so align again"); more.append(p); }
  const set = async (...a) => {
    const r = await cli("output", "set", o.id, ...a);
    $("output-error").textContent = r.ok ? "" : r.error.message;
    return r.ok;
  };
  const slider = (label, flag, min, max, step, value, show) => {
    const l = document.createElement("label"), t = document.createElement("span"), v = document.createElement("output"), i = document.createElement("input");
    let timer;
    Object.assign(i, { type: "range", min, max, step, value });
    const paint = () => { fill(i); v.textContent = show(+i.value); i.setAttribute("aria-valuetext", v.textContent); };
    i.oninput = () => { paint(); clearTimeout(timer); timer = setTimeout(() => set(flag, i.value), 120); };
    t.append(label, v);
    l.append(t, i);
    paint();
    more.append(l);
    return i;
  };
  const delay = slider(tr("Delay"), "--delay", 100, 10000, 10, o.delay_ms, (n) => tr("{n} s", { n: (n / 1000).toFixed(2) }));
  const row = document.createElement("div");
  row.className = "nudge";
  for (const [text, n, say] of [
    [tr("Way early"), 200, tr("Far ahead of the speaker: wait 0.2 s longer")],
    [tr("Early"), 20, tr("A little ahead of the speaker: wait 0.02 s longer")],
    [tr("Late"), -20, tr("A little behind the speaker: wait 0.02 s less")],
    [tr("Way late"), -200, tr("Far behind the speaker: wait 0.2 s less")],
  ]) {
    const b = document.createElement("button");
    Object.assign(b, { type: "button", textContent: text, title: say });
    b.setAttribute("aria-label", say);
    b.onclick = () => { delay.value = +delay.value + n; delay.oninput(); };
    row.append(b);
  }
  const hint = document.createElement("p");
  hint.className = "note";
  hint.textContent = tr("Still an echo? Is this output ahead of the speaker or behind it?");
  const auto = document.createElement("button");
  Object.assign(auto, { type: "button", className: "align", textContent: tr("Align automatically") });
  auto.onclick = () => align(o, auto);
  more.append(auto, hint, row);
  return more;
}

const WEEK = [["mon", tr("Mon")], ["tue", tr("Tue")], ["wed", tr("Wed")], ["thu", tr("Thu")], ["fri", tr("Fri")], ["sat", tr("Sat")], ["sun", tr("Sun")]];
function whenText({ at: time, days }) {
  if (!time) return "";
  const is = (...d) => d.join() === days.join();
  if (days.length === 7) return tr("daily at {time}", { time });
  if (is("mon", "tue", "wed", "thu", "fri")) return tr("weekdays at {time}", { time });
  if (is("sat", "sun")) return tr("weekends at {time}", { time });
  return tr("{days} at {time}", { time, days: WEEK.filter(([d]) => days.includes(d)).map(([, name]) => name).join(tr(", ")) });
}

// 場景：按一下就執行；設定改了就存，不需要儲存鈕。
let scenes = [];
async function loadScenes() {
  const r = await cli("scene", "list");
  if (!r.ok) return;
  scenes = r.data.scenes;
  $("scenes").replaceChildren(...scenes.map((s) => {
    const sub = [s.stop ? tr("Stops playing") : tr("Volume {n}", { n: s.volume }), !s.stop && s.fade_in ? tr("fades in over {n} min", { n: s.fade_in }) : "", !s.stop && s.minutes ? tr("stops after {n} min", { n: s.minutes }) : "", whenText(s)].filter(Boolean).join(tr("; "));
    const b = row("button", s.name, sub, "");
    b.onclick = () => runScene(s, b);
    return b;
  }));
  $("scene-list").replaceChildren(...scenes.map(sceneForm));
}
async function runScene(s, b) {
  const all = [...$("scenes").children];
  problem(null);
  all.forEach((x) => (x.disabled = true));
  b.setAttribute("aria-busy", "true");
  if (!s.stop && !status.running) starting = true;
  render();
  const r = await cli("scene", "run", s.id);
  starting = false;
  all.forEach((x) => (x.disabled = false));
  b.removeAttribute("aria-busy");
  if (!$("moon").hidden) back();
  await poll();
  await loadVolume();
  if (!r.ok) problem(r.error);
  else if (r.data.music === false) problem({ message: tr("The speaker is connected, but the music did not start"), fix: tr("Press play once in Spotify.") });
}
function sceneForm(s) {
  const box = document.createElement("section"), h = document.createElement("h3"), row = document.createElement("div");
  box.className = "set";
  h.textContent = s.name;
  const set = async (flag, value) => {
    const r = await cli("scene", "set", s.id, flag, value);
    $("scene-error").textContent = r.ok ? "" : r.error.message;
    if (r.ok) { s = r.data.scene; paintDays(); }
  };
  const field = (text, el, flag) => {
    const l = document.createElement("label");
    l.append(text, el);
    el.onchange = () => (el.checkValidity() ? set(flag, el.value || (flag === "--at" ? "off" : "0")) : void el.reportValidity());
    row.append(l);
  };
  const input = (o) => Object.assign(document.createElement("input"), o);
  const minutes = (now, all, none) => {
    const m = document.createElement("select");
    for (const n of [...new Set([0, ...all, now])].sort((a, b) => a - b)) m.append(new Option(n ? tr("{n} min", { n }) : none, n, false, n === now));
    return m;
  };
  if (!s.stop) {
    field(tr("Volume"), input({ type: "number", min: 0, max: 100, required: true, value: s.volume }), "--volume");
    field(tr("Play for"), minutes(s.minutes, [15, 30, 60, 120], tr("No limit")), "--minutes");
    field(tr("Fade in over"), minutes(s.fade_in, [5, 10, 15, 30], tr("Off")), "--fade-in");
  }
  field(tr("Runs at"), input({ type: "time", value: s.at || "" }), "--at");
  // 有設時間才需要選星期；至少留一天，要全部關掉就清除時間。
  const days = document.createElement("div");
  days.className = "days";
  days.setAttribute("role", "group");
  days.setAttribute("aria-label", tr("{name}: days", { name: s.name }));
  const chips = WEEK.map(([d, name]) => {
    const b = document.createElement("button");
    Object.assign(b, { type: "button", textContent: name });
    b.onclick = () => {
      const next = WEEK.map(([x]) => x).filter((x) => s.days.includes(x) !== (x === d));
      if (next.length) set("--days", next.join());
    };
    return [d, b];
  });
  days.append(...chips.map(([, b]) => b));
  const paintDays = () => {
    days.hidden = !s.at;
    for (const [d, b] of chips) b.setAttribute("aria-pressed", s.days.includes(d));
  };
  paintDays();
  box.append(h, row, days);
  return box;
}

// 睡眠定時
function sleepText() {
  const s = status.sleep;
  if (!status.running || !s) return "";
  return s.after_track ? tr("stops after this song") : tr("stops in {n} min", { n: Math.max(1, Math.ceil((s.until - Date.now() / 1000) / 60)) });
}
let sleepPick = "";
const sleepChips = [...[15, 30, 60].map((n) => [String(n), tr("{n} min", { n })]), ["track", tr("After this song")], ["off", tr("Timer off")]].map(([v, t]) => {
  const b = document.createElement("button");
  Object.assign(b, { type: "button", textContent: t });
  b.onclick = async () => {
    const r = await cli("sleep", v);
    sleepPick = r.ok ? v : "";
    if (r.ok) status.sleep = r.data.sleep;
    render();
    if (!r.ok) $("sleep-note").textContent = r.error.message;
  };
  return [v, b];
});
$("sleep").replaceChildren(...sleepChips.map(([, b]) => b));
function paintSleep() {
  const t = sleepText();
  for (const [v, b] of sleepChips) {
    b.disabled = !status.running;
    b.hidden = v === "off" && !t;
    b.setAttribute("aria-pressed", v !== "off" && !!t && (v === "track" ? !!status.sleep.after_track : v === sleepPick && !status.sleep.after_track));
  }
  $("sleep-note").textContent = !t ? (status.running ? "" : tr("Start playing to set this.")) : status.sleep.after_track ? tr("Stops after this song. Changing the song also stops it.") : tr("Fades out and {rest}.", { rest: t });
}

// 一層一層打開，返回時回到上一層。
const stack = [];
const enter = { where: () => { loadLists(); loadOutputs(); }, moon: loadScenes, scene: loadScenes, source: loadLists, steady: loadBuffer, auto: loadAuto, sync: () => { if (!aligning) loadOutputs(); }, doctor: () => check(), phone: openPhone, language: loadLanguages, settings: () => { loadAwake(); loadHotkeys(); loadBuffer(); loadAuto(); loadLanguages(); } };
function sheet(id, from) {
  stack.push([id, from]);
  $(id).hidden = false;
  $("home").inert = true;
  stack.slice(0, -1).forEach(([x]) => ($(x).inert = true));
  $(id).querySelector(".back").focus({ preventScroll: true });
  enter[id]?.();
}
function back() {
  const last = stack.pop();
  if (!last) return false;
  $(last[0]).hidden = true;
  const under = stack.at(-1);
  if (under) $(under[0]).inert = false; else $("home").inert = false;
  last[1]?.focus();
  return true;
}
document.querySelectorAll(".back").forEach((b) => (b.onclick = back));
document.querySelectorAll("[data-open]").forEach((b) => (b.onclick = () => sheet(b.dataset.open, b)));
for (const id of ["where", "moon", "settings"]) $(`open-${id}`).onclick = (e) => sheet(id, e.currentTarget);
$("stop").onclick = async () => { back(); await stop(); };
$("add").onsubmit = async (e) => {
  e.preventDefault();
  const a = $("address").value.trim();
  if (!a) return;
  const b = $("add").querySelector("button");
  b.disabled = true;
  $("add-error").textContent = "";
  const r = await cli("add", a);
  b.disabled = false;
  if (!r.ok) return void ($("add-error").textContent = r.error.message);
  $("address").value = "";
  $("add-box").open = false;
  device = r.data.added.id;
  await loadLists();
};

// 緩衝：換了會重新連接一次，音樂中斷十秒左右。
const BUFFERS = [[2, tr("Faster"), tr("2 s")], [5, tr("Steadier"), tr("5 s, survives short hiccups")], [8, tr("Steadiest"), tr("8 s, but skipping and pausing are slowest")]];
async function loadBuffer() {
  const r = await cli("buffer");
  if (r.ok) buffer = r.data.seconds;
  paintBuffer();
}
function paintBuffer() {
  $("buffer-name").textContent = BUFFERS.find(([n]) => n === buffer)?.[1] || "";
  $("net").textContent = netText()[1];
  $("lost").textContent = !status.running ? "" : status.lost_seconds ? tr("This time: about {n} s of sound lost, reconnected {times}×.", { n: status.lost_seconds, times: status.reconnects }) : tr("No dropout longer than 3 seconds this time.");
  $("buffers").replaceChildren(...BUFFERS.map(([n, name, sub]) => {
    const b = pick(name, sub, n === buffer, "", () => setBuffer(n));
    b.disabled = buffering;
    return b;
  }));
}
async function setBuffer(n) {
  buffering = true;
  buffer = n;
  paintBuffer();
  $("buffer-note").textContent = status.running ? tr("Reconnecting; the music stops for a moment") : "";
  const r = await cli("buffer", String(n));
  buffering = false;
  await poll();
  await loadBuffer();
  $("buffer-note").textContent = r.ok ? "" : r.error.message;
}

// 自動連接
async function loadAuto(...change) {
  const r = await cli("auto", ...change);
  $("auto-error").textContent = r.ok ? "" : r.error.message;
  if (r.ok) auto = r.data;
  if (!auto) return;
  $("auto-name").textContent = auto.enabled ? tr("On") : tr("Off");
  $("auto-on").checked = auto.enabled;
  $("auto-any").checked = auto.trigger === "any";
  $("auto-any").disabled = !auto.enabled;
  $("auto-note").textContent = tr("Never connects between 11 pm and 7 am. The volume is at most {n} when it connects. After you press “Stop sending to the speaker”, it waits until the music has paused once.", { n: auto.limit });
  $("auto-idle").replaceChildren(...[...new Set([5, 10, 30, auto.idle])].sort((a, b) => a - b).map((n) => {
    const b = document.createElement("button");
    Object.assign(b, { type: "button", textContent: tr("{n} min", { n }), disabled: !auto.enabled });
    b.setAttribute("aria-pressed", n === auto.idle);
    b.onclick = () => loadAuto("--idle", String(n));
    return b;
  }));
}
$("auto-on").onchange = () => loadAuto("--state", $("auto-on").checked ? "on" : "off");
$("auto-any").onchange = () => loadAuto("--trigger", $("auto-any").checked ? "any" : "spotify");

// 語言：選了就重新載入整個面板，回到這一頁。
async function loadLanguages() {
  const r = await cli("language");
  $("language-error").textContent = r.ok ? "" : r.error.message;
  if (!r.ok) return;
  const { setting, available } = r.data;
  const all = [["auto", tr("Same as Windows")], ...available.map((l) => [l.code, l.name])];
  $("language-name").textContent = all.find(([c]) => c === setting)[1];
  $("languages").replaceChildren(...all.map(([code, name]) => pick(name, "", code === setting, "", async () => {
    const r = await cli("language", code);
    if (!r.ok) return void ($("language-error").textContent = r.error.message);
    sessionStorage.setItem("open", "language");
    location.reload();
  })));
}

async function loadAwake(...change) {
  const r = await cli("awake", ...change);
  $("awake-note").textContent = r.ok ? "" : r.error.message;
  if (r.ok) $("awake").checked = r.data.enabled;
  else if (change.length) $("awake").checked = !$("awake").checked;
}
$("awake").onchange = () => loadAwake($("awake").checked ? "on" : "off");

async function loadHotkeys(on = null) {
  const r = await tauri.core.invoke("hotkeys", { on });
  $("hotkeys").checked = r.on;
  $("keys-help").hidden = !r.on;
  $("hotkeys-note").textContent = r.on && r.failed.length ? tr("Used by another program: {keys}", { keys: r.failed.join(tr(", ")) }) : "";
}
$("hotkeys").onchange = () => loadHotkeys($("hotkeys").checked);

async function check() {
  $("recheck").disabled = true;
  $("checks").replaceChildren();
  $("doctor-state").textContent = tr("Checking");
  const r = await cli("doctor", ...(device ? ["--device", device] : []));
  $("recheck").disabled = false;
  if (!r.ok) return void ($("doctor-state").textContent = r.error.message);
  const bad = r.data.checks.filter((c) => c.status === "fail" || c.status === "warn");
  $("doctor-state").textContent = bad.length ? tr("Things to fix: {n}", { n: bad.length }) : tr("Everything looks fine. If there is still no sound, check that your player uses the right output.");
  $("checks").replaceChildren(...bad.map((c) => {
    const li = document.createElement("li"), p = document.createElement("p");
    li.append(c.detail);
    p.textContent = FIX[c.code] || plain(c.fix);
    li.append(p);
    return li;
  }));
}
$("recheck").onclick = check;

async function openPhone() {
  $("qr").replaceChildren();
  $("phone-off").hidden = true;
  $("phone-state").textContent = tr("Turning on");
  let r = await cli("remote", "on");
  if (r.ok) r = await cli("remote", "qr");
  $("phone-state").textContent = r.ok ? tr("Scan with the camera") : r.error.message;
  $("phone-off").hidden = !r.ok;
  if (!r.ok) return;
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", r.data.path);
  $("qr").setAttribute("viewBox", `-4 -4 ${r.data.size + 8} ${r.data.size + 8}`);
  $("qr").append(path);
}
$("phone-off").onclick = async () => {
  const r = await cli("remote", "off");
  if (r.ok) back(); else $("phone-state").textContent = r.error.message;
};

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !back()) tauri.core.invoke("dismiss");
});
tauri.event.listen("keys", () => { poll(); loadVolume(); });
// 在面板以外的地方換了語言。
tauri.event.listen("language", () => location.reload());
tauri.event.listen("shown", (e) => {
  shown = e.payload;
  if (!shown) return;
  $("home").classList.remove("enter");
  void $("home").offsetWidth;
  $("home").classList.add("enter");
  poll();
  loadVolume();
});
mainVolume(document.querySelector(".main-volume"), document.querySelector(".main-level"));
setInterval(() => { if (shown) { poll(); watchVolume(); } }, 2000);
poll();
loadLists();
if (sessionStorage.getItem("open") === "language") {
  sessionStorage.removeItem("open");
  sheet("settings", $("open-settings"));
  sheet("language", document.querySelector("[data-open=language]"));
}
