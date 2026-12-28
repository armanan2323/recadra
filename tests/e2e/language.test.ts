/** The program in Russian: complete, readable, and changed while it runs. */
import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import type { Language } from "../../ui/src/bindings/Language.ts";
import { SERVICES } from "../../ui/src/lib/streaming.ts";
import { SAME, englishTexts } from "../../ui/src/test/english.ts";
import { App, until } from "./support/app.ts";
import { SIZES, everywhere, sticksOut } from "./support/everywhere.ts";

describe("the program in Russian", () => {
  let app: App;
  before(async () => {
    app = await App.start("language", { language: "ru" });
    await app.addSource("Фон", "color", { color: "#2040c0", size: { width: 1920, height: 1080 } });
    await app.addSource("Источник, название которого не помещается в список", "text", { text: "Текст" });
    // The settings for streaming show the most when both services are known.
    const { profile } = (await app.snapshot()).profile;
    const second = { enabled: true, server: SERVICES.twitch.address };
    const streaming = { ...profile.streaming, server: SERVICES.youtube.address, second };
    await app.call("set_profile", { profile: { ...profile, streaming } });
    await until("the encoder tests", async () => !(await app.snapshot()).encoders.testing, 90_000);
  });
  after(() => app.quit());

  /** Names that Windows, a driver or FFmpeg has given to something on this computer. */
  const namesHere = async (): Promise<string[]> => {
    const { ffmpeg } = (await app.snapshot()).app;
    const lists = await Promise.all([
      app.call<{ name: string }[]>("adapters"),
      app.call<{ name: string }[]>("displays"),
      app.call<{ name: string }[]>("audio_devices", { flow: "input" }),
      app.call<{ name: string }[]>("audio_devices", { flow: "output" }),
    ]);
    const { graphics } = (await app.status()).engine;
    const names = [...lists.flat().map((thing) => thing.name), graphics.adapter, ffmpeg?.version ?? ""];
    // The longest first, because one name can be the beginning of another one.
    return names.filter((name) => name !== "").sort((a, b) => b.length - a.length);
  };

  it("fits into every size", async () => {
    for (const [width, height] of SIZES) {
      await app.resize(width, height);
      await everywhere(app, async (where) => {
        assert.deepEqual(await app.page.evaluate(sticksOut), [], `${where} at ${width} x ${height}`);
      });
    }
    await app.resize(1280, 800);
  });

  it("has no English texts", async () => {
    const same = [...(await namesHere()).map((name) => name.replace(/[^\p{L}\p{N}\s]/gu, "\\$&")), SAME].join("|");
    await everywhere(app, async (where) => {
      assert.deepEqual(await app.page.evaluate(englishTexts, same), [], where);
    });
  });

  const title = (text: string) =>
    until(`the title ${text}`, async () => (await app.desktop("windows")).includes(text));
  const record = async () => {
    await app.recordHere();
    await app.button("Записать видео").click();
    await until("a second", async () => {
      const { recording } = (await app.status()).recorder;
      return (recording?.output.duration_ms ?? 0) >= 1000;
    });
  };

  it("names new things and shows messages in its language", async () => {
    const { profile, scenes } = await app.snapshot();
    assert.equal(profile.profile.name, "Основной");
    assert.equal(profile.profile.audio.track_names[1], "Дорожка 2");
    assert.equal(scenes.collection.name, "Сцены");
    assert.equal((await app.scene()).name, "Сцена");

    await record();
    await title("Запись - Recadra");
    await app.button(/^Остановить запись/).click();
    assert.match(await app.notice("Запись сохранена"), /^Запись сохранена: .+\.mkv\.$/);
    assert.equal((await app.lastRecording()).state, "complete");
  });

  it("changes to another language during a recording and keeps it", async () => {
    await record();
    await app.menu("Файл", "Настройки…");
    await app.dialog("Настройки").getByRole("combobox", { name: "Язык (Language)" }).selectOption("en");
    await app.button("Сохранить", { exact: true }).click();
    app.language = "en";
    // Everything has changed, also what was open already. Names belong to the user.
    await app.dialog("Settings").getByText("Appearance").waitFor();
    await app.page.keyboard.press("Escape");
    await app.panel("Scenes").getByText("Сцена").waitFor();
    assert.equal(await app.page.evaluate(() => document.documentElement.lang), "en");
    assert.equal((await app.snapshot()).settings.language, "en");
    await title("Recording - Recadra");
    await app.button(/^Stop recording/).click();
    await app.notice("Recording saved");
    assert.equal((await app.lastRecording()).state, "complete");

    await app.quit();
    app = await App.start("language", { keep: true });
    await app.menu("Help", "Setup assistant…");
    await app.dialog("Setup assistant").getByRole("combobox", { name: "Language (Язык)" }).selectOption("ru");
    app.language = "ru";
    await app.dialog("Помощник настройки").waitFor();
    await app.page.keyboard.press("Escape");
    await until("the setting", async () => (await app.snapshot()).settings.language === "ru");
  });

  it("gives the first names in the language that is chosen before", async () => {
    const other = await App.start("language-first", { welcome: false });
    const names = async () => {
      const { profile, profiles, scenes, collections } = await other.snapshot();
      const { audio, name } = profile.profile;
      const first = [name, scenes.collection.name, scenes.collection.scenes[0]?.name, audio.track_names[1]];
      return [...first, ...profiles.map((p) => p.name), ...collections.map((c) => c.name)].join();
    };
    const english = "Default,Scenes,Scene,Track 2,Default,Scenes";
    const russian = "Основной,Сцены,Сцена,Дорожка 2,Основной,Сцены";
    const choose = (title: string, name: string, language: Language) =>
      other.dialog(title).getByRole("combobox", { name }).selectOption(language);
    try {
      assert.equal(await names(), english);
      await choose("Welcome to Recadra", "Language (Язык)", "ru");
      await until("the Russian names", async () => (await names()) === russian);
      // A name that somebody has chosen stays.
      await other.call("rename_collection", { name: "Стрим" });
      await choose("Добро пожаловать в Recadra", "Язык (Language)", "en");
      await until("the English names", async () => (await names()) === english.replaceAll("Scenes", "Стрим"));
    } finally {
      await other.quit();
    }
  });
});
