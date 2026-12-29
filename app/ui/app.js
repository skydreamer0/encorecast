"use strict";
const $ = (id) => document.getElementById(id);
const tauri = window.__TAURI__;
const tingbo = (...args) => tauri.core.invoke("tingbo", { args });

// 指令列的做法文字是寫給 AI 與終端機的；面板改用看得到的按鈕說明。
const FIX = {
  device_not_found: "確認音響已開機，或按下方的音響名稱加入 IP。",
  device_unreachable: "確認音響已開機，並和電腦連到同一個網路。",
  engine_missing: "這一版需要先安裝 swyh-rs。",
  playback_stalled: "到「設定」按「沒聲音？」，看卡在哪裡。",
  taken_over: "要搶回來就再按一次播放。",
  source_not_found: "到「設定」改選聲音來源。",
  internal: "再按一次播放。",
};
const plain = (s) => (s || "")
  .replace(/執行 `tingbo stop`，再執行 `tingbo start`/, "先停止，再按播放，")
  .replaceAll("`tingbo start`", "播放")
  .replace(/執行 `tingbo volume 20`/, "把音響音量調高")
  .replace("用 --source 改選", "改選");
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
let devices = [], sources = [], outputs = [], device = "", source = "", level = null, setting = false, volumeTimer;

function problem(error) {
  $("problem").hidden = !error;
  if (error) {
    $("problem-what").textContent = error.message;
    $("problem-fix").textContent = FIX[error.code] || plain(error.fix);
  }
}

// 音量滑桿：點一下或一次拖曳最多加 MAX_UP，避免突然很大聲。
const MAX_UP = 15;
const fill = (i) => i.style.setProperty("--fill", `${((i.value - i.min) / (i.max - i.min)) * 100}%`);
function volume(input, out, send) {
  let base = null, wheel = 0;
  const now = () => +(input.dataset.now || 0);
  const show = (v) => {
    input.disabled = v === null;
    input.value = v ?? 0;
    input.dataset.now = v ?? 0;
    out.textContent = v ?? "–";
    fill(input);
  };
  const change = (v) => { v = Math.max(0, Math.min(100, v)); if (v !== now()) { show(v); send(v); } };
  input.addEventListener("pointerdown", () => (base = now()));
  for (const e of ["pointerup", "pointercancel"]) input.addEventListener(e, () => (base = null));
  input.addEventListener("input", () => {
    const v = Math.min(+input.value, (base ?? now()) + MAX_UP);
    if (v === now()) show(v); else change(v);
  });
  input.parentElement.addEventListener("wheel", (e) => {
    if (input.disabled) return;
    e.preventDefault();
    // 觸控板一次會送出很多小事件，累積滿一格才動 1。
    wheel += e.deltaMode ? Math.sign(e.deltaY) * 100 : e.deltaY;
    const n = Math.trunc(wheel / 100);
    wheel -= n * 100;
    if (n) change(now() - Math.sign(n));
  }, { passive: false });
  return { show, get held() { return base !== null; } };
}
let mains = [];
const paintLevel = () => mains.forEach((m) => { if (!m.held) m.show(level); });
function mainVolume(input, out) {
  const m = volume(input, out, (v) => {
    level = v;
    paintLevel();
    setting = true;
    clearTimeout(volumeTimer);
    volumeTimer = setTimeout(async () => {
      const r = await tingbo("volume", String(level), "--device", device);
      setting = false;
      if (!r.ok) problem(r.error);
    }, 150);
  });
  m.input = input;
  mains = [...mains.filter((x) => x.input.isConnected), m];
  m.show(level);
}
async function loadVolume() {
  const r = device ? await tingbo("volume", "--device", device) : { ok: false };
  if (setting || mains.some((m) => m.held)) return;
  level = r.ok ? r.data.volume : null;
  paintLevel();
}

function render() {
  const phase = stopping ? "stopping" : starting ? "starting" : status.phase;
  let text = { starting: "正在連接，最久約一分鐘", stopping: "正在停止", reconnecting: "正在重新連線", failed: "已中斷" }[phase] || "還沒連接";
  if (phase === "playing") {
    text = !status.source_silent ? "正在播放" : music.playing ? "收不到音樂，檢查聲音來源" : "已連接";
    const left = sleepText();
    if (left) text += `，${left}`;
  }
  $("state").textContent = text;
  $("name").textContent = devices.find((d) => d.id === device)?.name || (devices.length ? "選一台音響" : "還沒有音響");
  $("open-where").classList.toggle("live", phase === "playing");
  $("title").textContent = music.title || "還沒有音樂";
  $("artist").textContent = music.title ? music.artist || "" : "按播放會打開 Spotify";
  const busy = ["starting", "stopping"].includes(phase), on = status.running && music.playing;
  const b = $("toggle"), say = starting ? "取消連接" : on ? "暫停" : "播放";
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
  const r = await tingbo("music", "status");
  if (!r.ok) return;
  music = r.data;
  const key = music.title ? [music.title, music.artist, music.album].join("\n") : "";
  if (key !== coverKey) { coverKey = key; coverAgain = 2; }
  if (!coverAgain) return;
  coverAgain--;
  if (!key) { coverAgain = 0; return void ($("cover").hidden = true); }
  const c = await tingbo("music", "status", "--cover");
  if (key !== coverKey) return;
  const src = c.ok && c.data.title === music.title ? c.data.cover : null;
  if (src && $("cover").src !== src) $("cover").src = src;
  $("cover").hidden = !src;
}
async function poll() {
  if (polling) return;
  polling = true;
  try {
    const [r] = await Promise.all([tingbo("status"), loadMusic()]);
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
  const r = await tingbo("start", "--device", device, "--source", source);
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
  const r = await tingbo("stop");
  stopping = false;
  problem(r.ok ? null : r.error);
  await poll();
}
let acting = false;
async function act(what) {
  acting = true;
  render();
  const r = await tingbo("music", what);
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
    const sub = !d.online ? "沒有回應" : mine && status.phase === "playing" ? "正在播放" : "";
    const b = pick(d.name, sub, mine, "speaker", () => { device = d.id; level = null; lists(); render(); loadVolume(); if (status.running) start().then(lists); });
    if (!mine) return [b];
    const [l, i, o] = slider(`${d.name} 音量`);
    queueMicrotask(() => mainVolume(i, o));
    return [b, l];
  }));
  $("sources").replaceChildren(...sources.map((s) =>
    pick(s.name, s.windows_default ? "電腦目前的輸出" : "", s.name === source, "", () => { source = s.name; lists(); render(); if (status.running) start().then(loadOutputs); })));
  const s = sources.find((x) => x.name === source);
  $("source-note").textContent = s?.windows_default ? "這是電腦目前的輸出，電腦和音響會同時出聲。" : s ? "Spotify 等播放程式的輸出，也要選這一個。" : "";
}
async function loadLists() {
  const [d, s] = await Promise.all([tingbo("devices"), tingbo("sources")]);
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
  const r = await tingbo("output", "list");
  $("where-error").textContent = r.ok ? "" : r.error.message;
  if (!r.ok) return;
  outputs = r.data.outputs;
  $("also").replaceChildren(...outputs.filter((o) => o.on || (o.connected && !o.blocked)).flatMap(alsoRow));
  const picked = $("mic").value || r.data.mic, on = outputs.filter((o) => o.on);
  $("mic").replaceChildren(new Option("選一個", ""), ...r.data.mics.map((m) => new Option(m, m, false, m === picked)));
  $("outputs").replaceChildren(...on.map(outputForm));
  $("mic-row").hidden = !on.length;
  $("sync-empty").hidden = !!on.length;
}
function alsoRow(o) {
  const sub = !o.on ? "" : o.blocked || (!o.connected ? "沒有連上" : o.status === "failed" ? "播放失敗，會自動再試" : o.realign ? "需要重新對齊" : "一起播放");
  const l = row("label", short(o.name), sub, "screen"), c = document.createElement("input");
  Object.assign(c, { type: "checkbox", className: "switch", checked: o.on });
  c.setAttribute("role", "switch");
  l.append(c);
  const set = async (...a) => {
    const r = await tingbo("output", "set", o.id, ...a);
    $("where-error").textContent = r.ok ? "" : r.error.message;
    return r.ok;
  };
  c.onchange = async () => { if (await set("--state", c.checked ? "on" : "off")) loadOutputs(); else c.checked = !c.checked; };
  if (!o.on) return [l];
  const [v, i, out] = slider(`${short(o.name)} 音量`);
  let t;
  volume(i, out, (n) => { clearTimeout(t); t = setTimeout(() => set("--volume", String(n)), 120); }).show(o.volume);
  return [l, v];
}

// 錄音約 35 秒：先聽音響，再換這個輸出出聲。
let aligning = false;
async function align(o, button) {
  const say = (t) => ($("output-error").textContent = t);
  if (!status.running || status.source_silent) return say("先在音響播放音樂，再對齊。");
  if (!$("mic").value) { say("先選對齊用的麥克風。"); return $("mic").focus(); }
  aligning = true;
  say("");
  const lock = [...$("sync").querySelectorAll("input, select, button:not(.back)")].filter((x) => !x.disabled);
  lock.forEach((x) => (x.disabled = true));
  button.textContent = "正在聽音響，約 25 秒";
  const next = setTimeout(() => (button.textContent = "換這個輸出出聲，約 12 秒"), 24000);
  const r = await tingbo("output", "align", o.id, "--mic", $("mic").value);
  clearTimeout(next);
  aligning = false;
  lock.forEach((x) => (x.disabled = false));
  await loadOutputs();
  if (!r.ok) return say(`${r.error.message}。${r.error.fix}。`);
  const b = [...$("outputs").children].find((x) => x.dataset.id === o.id)?.querySelector(".align");
  if (b) b.textContent = `已對齊，延遲 ${(r.data.output.delay_ms / 1000).toFixed(2)} 秒`;
}
function outputForm(o) {
  const more = document.createElement("section"), h = document.createElement("h3");
  more.className = "tune";
  more.dataset.id = o.id;
  h.textContent = short(o.name);
  more.append(h);
  if (o.realign) { const p = document.createElement("p"); p.className = "note bad"; p.textContent = "音響斷過音，需要重新對齊"; more.append(p); }
  const set = async (...a) => {
    const r = await tingbo("output", "set", o.id, ...a);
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
  const delay = slider("延遲", "--delay", 100, 10000, 10, o.delay_ms, (n) => `${(n / 1000).toFixed(2)} 秒`);
  const row = document.createElement("div");
  row.className = "nudge";
  for (const [text, n, say] of [["早很多", 200, "比音響早很多，多等 0.2 秒"], ["早一點", 20, "比音響早一點，多等 0.02 秒"], ["晚一點", -20, "比音響晚一點，少等 0.02 秒"], ["晚很多", -200, "比音響晚很多，少等 0.2 秒"]]) {
    const b = document.createElement("button");
    Object.assign(b, { type: "button", textContent: text, title: say });
    b.setAttribute("aria-label", say);
    b.onclick = () => { delay.value = +delay.value + n; delay.oninput(); };
    row.append(b);
  }
  const hint = document.createElement("p");
  hint.className = "note";
  hint.textContent = "還有回音的話，這個輸出比音響早還是晚？";
  const auto = document.createElement("button");
  Object.assign(auto, { type: "button", className: "align", textContent: "自動對齊" });
  auto.onclick = () => align(o, auto);
  more.append(auto, hint, row);
  return more;
}

// 場景：按一下就執行；設定改了就存，不需要儲存鈕。
let scenes = [];
async function loadScenes() {
  const r = await tingbo("scene", "list");
  if (!r.ok) return;
  scenes = r.data.scenes;
  $("scenes").replaceChildren(...scenes.map((s) => {
    const sub = [s.stop ? "停止播放" : `音量 ${s.volume}`, !s.stop && s.minutes ? `${s.minutes} 分鐘後停` : "", s.at ? `每天 ${s.at}` : ""].filter(Boolean).join("，");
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
  const r = await tingbo("scene", "run", s.id);
  starting = false;
  all.forEach((x) => (x.disabled = false));
  b.removeAttribute("aria-busy");
  if (!$("moon").hidden) back();
  await poll();
  await loadVolume();
  if (!r.ok) problem(r.error);
  else if (r.data.music === false) problem({ message: "音響已連接，但音樂沒有開始", fix: "在 Spotify 按一次播放。" });
}
function sceneForm(s) {
  const box = document.createElement("section"), h = document.createElement("h3"), row = document.createElement("div");
  box.className = "set";
  h.textContent = s.name;
  const field = (text, el, flag) => {
    const l = document.createElement("label");
    l.append(text, el);
    el.onchange = async () => {
      if (!el.checkValidity()) return void el.reportValidity();
      const r = await tingbo("scene", "set", s.id, flag, el.value || (flag === "--at" ? "off" : "0"));
      $("scene-error").textContent = r.ok ? "" : r.error.message;
    };
    row.append(l);
  };
  const input = (o) => Object.assign(document.createElement("input"), o);
  if (!s.stop) {
    field("音量", input({ type: "number", min: 0, max: 100, required: true, value: s.volume }), "--volume");
    const m = document.createElement("select");
    for (const n of [...new Set([0, 15, 30, 60, 120, s.minutes])].sort((a, b) => a - b)) m.append(new Option(n ? `${n} 分鐘` : "不停", n, false, n === s.minutes));
    field("播多久", m, "--minutes");
  }
  field("每天自動", input({ type: "time", value: s.at || "" }), "--at");
  box.append(h, row);
  return box;
}

// 睡眠定時
function sleepText() {
  const s = status.sleep;
  if (!status.running || !s) return "";
  return s.after_track ? "播完這首停" : `${Math.max(1, Math.ceil((s.until - Date.now() / 1000) / 60))} 分鐘後停`;
}
let sleepPick = "";
const sleepChips = [["15", "15 分鐘"], ["30", "30 分鐘"], ["60", "60 分鐘"], ["track", "播完這首"], ["off", "取消"]].map(([v, t]) => {
  const b = document.createElement("button");
  Object.assign(b, { type: "button", textContent: t });
  b.onclick = async () => {
    const r = await tingbo("sleep", v);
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
  $("sleep-note").textContent = t ? `${t}，會慢慢變小聲。`.replace("播完這首停，會慢慢變小聲", "播完這首就停。手動換歌也會停") : status.running ? "" : "開始播放後才能設定。";
}

// 一層一層打開，返回時回到上一層。
const stack = [];
const enter = { where: () => { loadLists(); loadOutputs(); }, moon: loadScenes, scene: loadScenes, source: loadLists, steady: loadBuffer, sync: () => { if (!aligning) loadOutputs(); }, doctor: () => check(), phone: openPhone, settings: () => { loadHotkeys(); loadBuffer(); } };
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
  const r = await tingbo("add", a);
  b.disabled = false;
  if (!r.ok) return void ($("add-error").textContent = r.error.message);
  $("address").value = "";
  $("add-box").open = false;
  device = r.data.added.id;
  await loadLists();
};

// 緩衝：換了會重新連接一次，音樂中斷十秒左右。
let buffer = 0, buffering = false;
const BUFFERS = [[2, "反應快", "2 秒"], [5, "較穩", "5 秒，撐得過短暫卡頓"], [8, "最穩", "8 秒，換歌和暫停也最慢"]];
async function loadBuffer() {
  const r = await tingbo("buffer");
  if (r.ok) buffer = r.data.seconds;
  paintBuffer();
}
function paintBuffer() {
  $("buffer-name").textContent = BUFFERS.find(([n]) => n === buffer)?.[1] || "";
  $("lost").textContent = !status.running ? "" : status.lost_seconds ? `這次播放少播約 ${status.lost_seconds} 秒，重連 ${status.reconnects} 次。` : "這次播放沒有偵測到 3 秒以上的斷音。";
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
  $("buffer-note").textContent = status.running ? "正在重新連接，音樂會停一下" : "";
  const r = await tingbo("buffer", String(n));
  buffering = false;
  await poll();
  await loadBuffer();
  $("buffer-note").textContent = r.ok ? "" : r.error.message;
}

async function loadHotkeys(on = null) {
  const r = await tauri.core.invoke("hotkeys", { on });
  $("hotkeys").checked = r.on;
  $("keys-help").hidden = !r.on;
  $("hotkeys-note").textContent = r.on && r.failed.length ? `${r.failed.join("、")} 已被其他程式使用。` : "";
}
$("hotkeys").onchange = () => loadHotkeys($("hotkeys").checked);

async function check() {
  $("recheck").disabled = true;
  $("checks").replaceChildren();
  $("doctor-state").textContent = "正在檢查";
  const r = await tingbo("doctor", ...(device ? ["--device", device] : []));
  $("recheck").disabled = false;
  if (!r.ok) return void ($("doctor-state").textContent = r.error.message);
  const bad = r.data.checks.filter((c) => c.status === "fail" || c.status === "warn");
  $("doctor-state").textContent = bad.length ? `找到 ${bad.length} 個地方要處理` : "都正常。還是沒聲音的話，確認播放程式的輸出選對了。";
  $("checks").replaceChildren(...bad.map((c) => {
    const li = document.createElement("li"), p = document.createElement("p");
    li.append(c.detail);
    p.textContent = plain(c.fix);
    li.append(p);
    return li;
  }));
}
$("recheck").onclick = check;

async function openPhone() {
  $("qr").replaceChildren();
  $("phone-off").hidden = true;
  $("phone-state").textContent = "正在開啟";
  let r = await tingbo("remote", "on");
  if (r.ok) r = await tingbo("remote", "qr");
  $("phone-state").textContent = r.ok ? "用相機掃描" : r.error.message;
  $("phone-off").hidden = !r.ok;
  if (!r.ok) return;
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", r.data.path);
  $("qr").setAttribute("viewBox", `-4 -4 ${r.data.size + 8} ${r.data.size + 8}`);
  $("qr").append(path);
}
$("phone-off").onclick = async () => {
  const r = await tingbo("remote", "off");
  if (r.ok) back(); else $("phone-state").textContent = r.error.message;
};

document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !back()) tauri.core.invoke("dismiss");
});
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
setInterval(() => { if (shown) poll(); }, 2000);
poll();
loadLists();
