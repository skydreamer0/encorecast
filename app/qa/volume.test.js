"use strict";
// 音量滑桿（面板與手機頁共用）：顯示音量不會送出，只有使用者操作才會。執行：node --test app/qa/volume.test.js
const test = require("node:test"), assert = require("node:assert"), fs = require("node:fs"), path = require("node:path");
const code = fs.readFileSync(path.join(__dirname, "../ui/volume.js"), "utf8");
const volume = new Function(`${code}; return volume;`)();

function setup() {
  const element = () => { const on = {}; return { on, addEventListener: (e, f) => (on[e] = f), fire: (e, x) => on[e](x) }; };
  const input = Object.assign(element(), { min: 0, max: 100, value: 0, dataset: {}, style: { setProperty() {} }, parentElement: element() });
  const out = {}, sent = [], slider = volume(input, out, (v) => sent.push(v));
  const drag = (v) => { input.value = v; input.fire("input"); };
  return { input, out, sent, slider, drag };
}

test("漸強時一路更新顯示，不會送出音量", () => {
  const { input, out, sent, slider } = setup();
  for (const v of [1, 2, 3, null, 4, 10]) slider.show(v);
  assert.deepEqual([sent, input.value, out.textContent], [[], 10, 10]);
});

test("漸強途中拖曳、按加減或滾輪，都會送出", () => {
  const { input, sent, slider, drag } = setup();
  slider.show(4);
  input.fire("pointerdown");
  assert.equal(slider.held, true);
  drag(8);
  input.fire("pointerup");
  slider.step(-1);
  input.parentElement.fire("wheel", { deltaY: -100, deltaMode: 0, preventDefault() {} });
  assert.deepEqual([sent, slider.held], [[8, 7, 8], false]);
});
