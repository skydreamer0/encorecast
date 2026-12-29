// 假的 encorecast.exe。?s= 可用 stopped、playing、silent、failed、none；?lang= 可用 en、zh-TW
const TW = () => (sessionStorage.getItem("lang") || new URLSearchParams(location.search).get("lang") || "zh-TW") === "zh-TW";
const w = (zh, en) => (TW() ? zh : en);
const s = new URLSearchParams(location.search).get("s") || "stopped";
const m = { on: s === "playing" || s === "silent", volume: 15, calls: [], devices: s === "none" ? [] : [{ id: "a", name: w("客廳 Onyx", "Living room Onyx"), online: true }, { id: "b", name: w("書房", "Study"), online: false }] };
m.music = { list: [w("一首示範的歌", "A sample song"), w("名字非常非常長所以一定放不下一整行的示範歌曲", "A sample song whose name is so long that it never fits on one line")], open: m.on, playing: s === "playing" };
m.music.title = m.on ? m.music.list[0] : null;
window.mock = m;
const ok = (data) => ({ ok: true, data }), bad = (code, message, fix = "") => ({ ok: false, error: { code, message, fix } });
const wait = (t) => new Promise((r) => setTimeout(r, t));
window.__TAURI__ = {
  event: { listen(name, f) { (m.on_ ??= {})[name] = f; } },
  core: { async invoke(name, { args, on } = {}) {
    if (name === "hotkeys") { if (on !== null) m.hotkeys = on; return { on: m.hotkeys ?? true, failed: m.hotkeyFails || [] }; }
    if (name === "texts") return { language: w("zh-TW", "en"), texts: w(LOCALES["zh-TW"], {}) };
    if (name === "dismiss") return void m.calls.push("dismiss");
    m.calls.push(args.join(" "));
    switch (args[0]) {
      case "status": return ok(m.on ? { running: true, phase: "playing", device: w("客廳 Onyx", "Living room Onyx"), position: "0:02:44", network: m.network || new URLSearchParams(location.search).get("net") || "good", lost_seconds: m.lost ?? 12, reconnects: 1, source_silent: s === "silent" || !m.music.playing, sleep: m.sleep || null } : { running: false, phase: s === "failed" && !m.touched ? "failed" : "stopped", error: { code: "taken_over", message: w("音響改播其他來源，已停止轉送", "The speaker switched to another source, so streaming stopped") } });
      case "music": {
        const t = m.music;
        if (args[1] === "play") { t.open = t.playing = true; t.title ||= t.list[0]; }
        if (args[1] === "pause") t.playing = false;
        if (["next", "previous"].includes(args[1])) t.title = t.list[(t.list.indexOf(t.title) + 1) % t.list.length];
        const c = `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 300"><rect width="300" height="300" fill="${t.title === t.list[0] ? "#7a3f2a" : "#28505a"}"/><circle cx="200" cy="120" r="70" fill="#e9a26b"/><path d="M0 220Q90 160 180 210T300 200V300H0Z" fill="#2b1613"/></svg>`)}`;
        return ok({ open: t.open, playing: t.playing, title: t.title, artist: t.title && w("示範歌手", "Sample artist"), album: "", can_next: t.open, can_previous: t.open, ...(args[2] ? { cover: m.noCover ? null : c } : {}) });
      }
      case "buffer":
        if (args[1]) { await wait(m.slow || 300); if (m.bufferFails) return bad("playback_stalled", w("在時限內沒有開始播放", "Playback did not start in time")); m.buffer = +args[1]; }
        return ok({ seconds: m.buffer || 2, default: 2 });
      case "auto": {
        m.auto ??= { enabled: false, idle: 10, limit: 20, trigger: "spotify" };
        if (m.autoFails) return bad("internal", w("無法儲存設定", "Could not save"));
        for (let i = 1; i < args.length; i += 2) { const k = args[i].slice(2), v = args[i + 1]; if (k === "state") m.auto.enabled = v === "on"; else m.auto[k] = /^\d+$/.test(v) ? +v : v; }
        return ok({ ...m.auto });
      }
      case "awake": if (args[1]) m.awake = args[1] === "on"; return ok({ enabled: m.awake ?? true });
      case "sleep":
        if (args[1] && !m.on) return bad("usage", w("目前沒有播放到音響", "Nothing is playing on the speaker"));
        if (args[1]) m.sleep = args[1] === "off" ? null : args[1] === "track" ? { after_track: true } : { until: Date.now() / 1000 + args[1] * 60 };
        return ok({ sleep: m.sleep || null });
      case "language":
        if (args[1]) { if (m.languageFails) return bad("internal", "x"); sessionStorage.setItem("lang", args[1] === "auto" ? "zh-TW" : args[1]); sessionStorage.setItem("setting", args[1]); }
        return ok({ setting: sessionStorage.getItem("setting") || "auto", available: [{ code: "en", name: "English" }, { code: "zh-TW", name: "繁體中文" }] });
      case "devices": return ok({ devices: m.devices, default: "a" });
      case "sources": return ok({ sources: [{ name: "Realtek Digital Output (Realtek USB Audio)", selected: true }, { name: w("喇叭 (High Definition Audio)", "Speakers (High Definition Audio)"), windows_default: true }] });
      case "volume": if (m.volumeFails) return bad("device_unreachable", "x"); if (/^\d+$/.test(args[1])) m.volume = +args[1]; return ok({ volume: m.volume });
      case "add": await wait(200); if (args[1] !== "192.0.2.10") return bad("device_unreachable", w(`在 ${args[1]} 找不到 DLNA 音響`, `No DLNA speaker was found at ${args[1]}`)); m.devices.push({ id: "c", name: w("新音響", "New speaker"), online: true }); return ok({ added: { id: "c" } });
      case "start": m.touched = true; await wait(m.slow || 300); if (m.cancel) { m.cancel = false; return bad("internal", w("啟動過程中被停止", "It was stopped while starting")); } m.on = true; return ok({});
      case "stop": m.touched = true; m.cancel = !m.on; await wait(100); m.on = false; return ok({});
      case "output": {
        m.outputs ??= [["r", "Realtek Digital Output (Realtek USB Audio)", w("這是聲音來源，不能延遲", "This is the sound source and cannot be delayed")], ["v", w("喇叭 (Virtual Mixer)", "Speakers (Virtual Mixer)"), w("虛擬輸出可能產生回音", "A virtual output may cause an echo")], ["lg", "Monitor (HDMI Audio)", null]].map(([id, name, blocked]) => ({ id, name, blocked, on: false, volume: 30, delay_ms: 3000, connected: true, status: null }));
        const o = m.outputs.find((x) => x.id === args[2]);
        if (args[1] === "set") {
          if (m.outputFails) return bad("audio_failed", w("Windows 音訊錯誤", "Windows audio error"));
          const k = { "--state": "on", "--volume": "volume", "--delay": "delay_ms" }[args[3]];
          o[k] = k === "on" ? args[4] === "on" : +args[4];
          return ok({ output: o });
        }
        if (args[1] === "align") {
          await wait(m.slow || 400);
          if (m.notHeard) return bad("not_heard", w("麥克風聽不清楚音響", "The microphone could not hear the speaker clearly"), w("把麥克風移近音響，再試一次", "Move the microphone closer to the speaker and try again"));
          Object.assign(o, { on: true, delay_ms: 3511 }); m.mic = args[4];
          return ok({ output: o });
        }
        return ok({ outputs: m.outputs, mics: [w("麥克風 (Realtek USB Audio)", "Microphone (Realtek USB Audio)"), w("耳麥式麥克風 (Headset)", "Headset (Headset)")], mic: m.mic || "" });
      }
      case "scene": {
        m.scenes ??= [["home", w("回家", "Home"), 15, 0], ["morning", w("早晨", "Morning"), 10, 60], ["sleep", w("睡前", "Bedtime"), 8, 30], ["away", w("出門", "Leaving"), 0, 0]].map(([id, name, volume, minutes]) => ({ id, name, volume, minutes, fade_in: id === "morning" ? 10 : 0, stop: id === "away", at: id === "morning" ? "07:30" : null, days: "mon,tue,wed,thu,fri,sat,sun".split(",") }));
        const x = m.scenes.find((s) => s.id === args[2]);
        if (args[1] === "set") { const k = args[3].slice(2).replace("-", "_"); if (m.sceneFails) return bad("internal", w("無法儲存設定", "Could not save")); x[k] = k === "at" ? (args[4] === "off" ? null : args[4]) : k === "days" ? args[4].split(",") : +args[4]; return ok({ scene: { ...x } }); }
        if (args[1] === "run") { await wait(400); m.touched = true; m.on = !x.stop; if (!x.stop) m.volume = x.volume; return ok({ scene: x.name, done: true, music: !m.noMusic }); }
        return ok({ scenes: m.scenes });
      }
      case "remote": m.remote = args[1] === "off" ? false : true; return ok({ on: m.remote, size: 33, path: "M0 0h7v7h-7zM26 0h7v7h-7zM0 26h7v7h-7zM12 12h9v9h-9z" });
      case "doctor": await wait(200); return ok({ checks: m.checks || [{ status: "ok", detail: "x" }, { status: "warn", detail: w("這個輸出目前沒有聲音", "This output is silent right now"), fix: w("開始播放音樂，並確認播放程式的輸出選「Realtek」", "Play some music, and make sure the player's output is set to “Realtek”") }, { status: "fail", detail: w("有封鎖規則擋住音響連進來（封鎖優先於允許）", "A firewall rule blocks the speaker from connecting; block rules win over allow rules"), fix: w("先刪除 swyh-rs-cli.exe 的封鎖規則", "Delete the rule that blocks swyh-rs-cli.exe") }] });
    }
  } },
};
