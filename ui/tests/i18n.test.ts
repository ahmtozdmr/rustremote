import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { beforeEach, test } from "node:test";
import { detectLang, getLang, LOCALES, localeTitle, packText, setLang, suggestLang, t } from "../src/i18n/index.ts";

Object.assign(globalThis, { document: { documentElement: { lang: "" } } });
const system = (lang: string) => Object.defineProperty(globalThis, "navigator", { value: { language: lang, languages: [lang] }, configurable: true });
const packs = JSON.parse(readFileSync(new URL("../src/data/packs.de.json", import.meta.url), "utf8")) as Record<string, string>;

beforeEach(async () => {
  suggestLang(null);
  await setLang("en");
});

test("every language can be read and has its own texts", async () => {
  for (const lang of Object.keys(LOCALES)) {
    await setLang(lang);
    assert.equal(getLang(), lang);
    assert.equal(document.documentElement.lang, lang);
    assert.equal(t("common.cancel") === "Cancel", lang === "en", lang);
  }
});

test("only the languages no native speaker has read are marked", () => {
  assert.equal(localeTitle(LOCALES.tr), "Türkçe");
  assert.equal(localeTitle(LOCALES.de), "Deutsch (beta)");
});

test("the language asked for last wins over one that is still being read", async () => {
  const slow = setLang("de");
  await setLang("tr");
  await slow;
  assert.equal(getLang(), "tr");
});

test("ready-made commands follow the language", async () => {
  const [english, german] = Object.entries(packs).find(([a, b]) => a !== b)!;
  assert.equal(packText(english), undefined);
  await setLang("de");
  assert.equal(packText(english), german);
});

test("the start language comes from the installer, then the system, then English", () => {
  system("de-AT");
  assert.equal(detectLang(), "de");
  suggestLang("fr");
  assert.equal(detectLang(), "fr");
  suggestLang("xx");
  assert.equal(detectLang(), "de");
  system("ja-JP");
  assert.equal(detectLang(), "en");
});
