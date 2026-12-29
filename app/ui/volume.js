"use strict";
// 面板與手機頁共用。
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
  return { show, step: (n) => { if (!input.disabled) change(now() + n); }, get held() { return base !== null; } };
}
