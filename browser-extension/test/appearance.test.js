import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { normalizeAppearance, setupAppearance, themes } from "../appearance.js";

function popup() {
  const fields = Object.fromEntries(["design", "mode", "appearance-status"].map(id => [id, {
    value: "", textContent: "", listeners: {},
    addEventListener(event, callback) { this.listeners[event] = callback; },
  }]));
  return { fields, documentElement: { dataset: {} }, getElementById: id => fields[id] };
}

test("appearance defaults are dark Ink & Lemon and unknown data is discarded", () => {
  assert.deepEqual(normalizeAppearance(null), { theme: "ink-lemon", dark: true });
  assert.deepEqual(normalizeAppearance({ theme: "missing", dark: "false", password: "synthetic" }), { theme: "ink-lemon", dark: true });
});

test("retired Arcade preferences fall back to Ink & Lemon and retain mode", () => {
  assert.equal(themes.length, 4);
  for (const dark of [true, false]) {
    assert.deepEqual(normalizeAppearance({ theme: "arcade-cabinet", dark }), { theme: "ink-lemon", dark });
  }
});

test("every theme and mode is saved, restored and applied without credential data", async () => {
  const css = await readFile(new URL("../popup.css", import.meta.url), "utf8");
  const html = await readFile(new URL("../popup.html", import.meta.url), "utf8");
  let saved = { theme: "type-foundry", dark: false };
  const storage = {
    async get(key) { assert.equal(key, "appearance"); return { appearance: saved }; },
    async set(value) { assert.deepEqual(Object.keys(value), ["appearance"]); saved = value.appearance; },
  };
  const document = popup();
  await setupAppearance(document, storage);
  assert.deepEqual(document.documentElement.dataset, { theme: "type-foundry", mode: "light" });
  for (const theme of themes) {
    assert.ok(html.includes(`value="${theme}"`));
    if (theme !== "ink-lemon") assert.ok(css.includes(`[data-theme=${theme}][data-mode=light]`));
    for (const dark of [true, false]) {
      document.fields.design.value = theme;
      await document.fields.design.listeners.change();
      document.fields.mode.value = dark ? "dark" : "light";
      await document.fields.mode.listeners.change();
      assert.deepEqual(saved, { theme, dark });
      const reopened = popup();
      await setupAppearance(reopened, storage);
      assert.deepEqual(reopened.documentElement.dataset, { theme, mode: dark ? "dark" : "light" });
    }
  }
});

test("storage failures keep the popup usable and explain unsaved appearance", async () => {
  const document = popup();
  const storage = { async get() { throw new Error("unavailable"); }, async set() { throw new Error("unavailable"); } };
  await setupAppearance(document, storage);
  assert.match(document.fields["appearance-status"].textContent, /could not be loaded/);
  document.fields.design.value = "candy-cloud";
  await document.fields.design.listeners.change();
  assert.equal(document.documentElement.dataset.theme, "candy-cloud");
  assert.match(document.fields["appearance-status"].textContent, /could not be saved/);
});
