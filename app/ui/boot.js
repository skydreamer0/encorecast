"use strict";
// 先拿到文字再啟動面板，才不會先閃過英文。
window.__TAURI__.core.invoke("texts").catch(() => ({ language: "en", texts: {} })).then((r) => {
  translatePage(r.language, r.texts);
  document.documentElement.classList.remove("loading");
  const s = document.createElement("script");
  s.src = "app.js";
  document.body.append(s);
});
