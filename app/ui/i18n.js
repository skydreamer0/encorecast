"use strict";
// 介面文字。面板與手機頁共用；畫面與程式直接寫英文，這裡換成目前語言，沒有翻譯的就顯示英文。
let TABLE = {};
const tr = (s, values = {}) => (TABLE[s] ?? s).replace(/\{(\w+)\}/g, (all, k) => values[k] ?? all);
function translatePage(language, table) {
  TABLE = table;
  document.documentElement.lang = language;
  const skip = (n) => n.parentElement.closest("script, style");
  const walk = document.createTreeWalker(document.documentElement, NodeFilter.SHOW_TEXT);
  while (walk.nextNode()) {
    const n = walk.currentNode, s = n.data.trim();
    if (s && s in TABLE && !skip(n)) n.data = n.data.replace(s, () => TABLE[s]);
  }
  for (const a of ["aria-label", "placeholder"]) {
    for (const e of document.querySelectorAll(`[${a}]`)) e.setAttribute(a, tr(e.getAttribute(a)));
  }
}
