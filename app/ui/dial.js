"use strict";
// 圓形網布喇叭＝音量旋鈕。面板與手機頁共用。
// 避免突然很大聲：點一下不會跳音量，靠近圓心不算轉動，一次拖曳最多加 MAX_UP。
function createDial(host, onVolume) {
  const NS = "http://www.w3.org/2000/svg", SWEEP = 270, C = 124, MAX_UP = 15, NOTCH = 100;
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 248 248");
  svg.setAttribute("aria-hidden", "true");
  const disc = document.createElementNS(NS, "circle");
  disc.setAttribute("class", "disc");
  for (const [k, v] of [["cx", C], ["cy", C], ["r", 123]]) disc.setAttribute(k, v);
  svg.append(disc);
  const dots = [];
  for (let r = 60; r <= 114; r += 9) {
    const n = Math.round((2 * Math.PI * r) / 9);
    for (let i = 0; i < n; i++) {
      const deg = (i / n) * 360, a = ((deg + 90 + 45) * Math.PI) / 180;
      const d = document.createElementNS(NS, "circle");
      d.setAttribute("cx", (C + r * Math.cos(a)).toFixed(2));
      d.setAttribute("cy", (C + r * Math.sin(a)).toFixed(2));
      d.setAttribute("r", 2.1);
      d.style.setProperty("--turn", (deg / 360).toFixed(3));
      dots.push([d, deg]);
      svg.append(d);
    }
  }
  host.prepend(svg);
  let value = null, last = null, exact = 0, ceiling = 100, wheel = 0;
  const set = (v) => {
    value = v;
    for (const [d, deg] of dots) d.classList.toggle("lit", v !== null && v > 0 && deg <= (v / 100) * SWEEP);
    host.setAttribute("aria-disabled", v === null);
    if (v === null) host.removeAttribute("aria-valuenow");
    else host.setAttribute("aria-valuenow", v);
  };
  const change = (v) => {
    if (value === null) return;
    v = Math.max(0, Math.min(100, Math.round(v)));
    if (v !== value) { set(v); onVolume(v); }
  };
  const point = (e) => {
    const b = host.getBoundingClientRect();
    const x = e.clientX - b.left - b.width / 2, y = e.clientY - b.top - b.height / 2;
    return { deg: (Math.atan2(y, x) * 180) / Math.PI, near: Math.hypot(x, y) < b.width * 0.2 };
  };
  host.addEventListener("pointerdown", (e) => {
    if (e.target.closest("button") || value === null) return;
    host.setPointerCapture(e.pointerId);
    last = point(e).deg;
    exact = value;
    ceiling = Math.min(100, value + MAX_UP);
    host.classList.add("turning");
  });
  host.addEventListener("pointermove", (e) => {
    if (last === null) return;
    const p = point(e), move = ((p.deg - last + 540) % 360) - 180;
    last = p.deg;
    if (p.near) return;
    exact = Math.max(0, Math.min(ceiling, exact + (move / SWEEP) * 100));
    change(exact);
  });
  const end = () => { last = null; host.classList.remove("turning"); };
  host.addEventListener("pointerup", end);
  host.addEventListener("pointercancel", end);
  host.addEventListener("wheel", (e) => {
    e.preventDefault();
    // 觸控板一次會送出很多小事件，累積滿一格才動 1。
    wheel += e.deltaMode ? Math.sign(e.deltaY) * NOTCH : e.deltaY;
    const n = Math.trunc(wheel / NOTCH);
    wheel -= n * NOTCH;
    if (n) change(value - Math.sign(n));
  }, { passive: false });
  host.addEventListener("keydown", (e) => {
    if (e.target !== host) return;
    const step = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1, PageUp: 5, PageDown: -5 }[e.key];
    if (step) { e.preventDefault(); change(value + step); }
  });
  set(null);
  return { set, step: (n) => change(value + n), get turning() { return last !== null; } };
}
