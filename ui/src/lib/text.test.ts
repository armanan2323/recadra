import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { matches } from "../settings/parts";
import { bytes, count, decibels, fps, kbps, number, roughTime, seconds, written } from "./format";
import { shownCombo } from "./keys";
import { said, searchWords, setLanguage, t, unitText } from "./text";

afterEach(() => setLanguage("en"));

describe("texts in English", () => {
  it("are what stands in the code", () => {
    expect(t("Save")).toBe("Save");
    expect(t("Between {min} and {max}", { min: 1, max: "2" })).toBe("Between 1 and 2");
    expect(said("The recording has ended.")).toBe("The recording has ended.");
  });

  it("do not show what only tells them apart", () => {
    expect(t("Go live|plate")).toBe("Go live");
    expect(shownCombo("Ctrl+Left")).toBe("Ctrl+Left");
  });
});

describe("texts in Russian", () => {
  beforeEach(() => setLanguage("ru"));

  it("contain the values", () => {
    expect(document.documentElement.lang).toBe("ru");
    expect(t("Between {min} and {max}", { min: 1, max: "2" })).toBe("От 1 до 2");
    // A value is no text, even if it looks like one.
    expect(t("Show {name}", { name: "{name}" })).toBe("Показать «{name}»");
    expect(t("Go live")).not.toBe(t("Go live|plate"));
  });

  it("have numbers and units of the language", () => {
    expect(number(1.5, 1)).toBe("1,5");
    expect(written(-0.25)).toBe("-0,25");
    expect(written(12_000)).toBe("12000");
    expect(bytes(512)).toBe("512\u00a0байт");
    expect(bytes(1536)).toBe("1,50\u00a0КБ");
    expect(kbps(12_500)).toBe("12,5\u00a0Мбит/с");
    expect(decibels(-6)).toBe("−6,0\u00a0дБ");
    expect(fps({ num: 60_000, den: 1001 })).toBe("59,94");
    expect([5, 95].map(seconds)).toEqual(["5\u00a0с", "1:35\u00a0мин"]);
    expect(roughTime(7200)).toBe("примерно 2 ч");
    expect(unitText("BPM")).toBe("BPM");
  });

  it("count with the right word", () => {
    expect([1, 2, 5, 11, 21, 22, 112].map((n) => count(n, "frame"))).toEqual([
      "1\u00a0кадр",
      "2\u00a0кадра",
      "5\u00a0кадров",
      "11\u00a0кадров",
      "21\u00a0кадр",
      "22\u00a0кадра",
      "112\u00a0кадров",
    ]);
  });

  it("name the keys that have a Russian name", () => {
    expect(shownCombo("Ctrl+Shift+Left")).toBe("Ctrl+Shift+Влево");
    expect(shownCombo("Alt+F9")).toBe("Alt+F9");
  });

  it("are found by the search in both languages and without ё", () => {
    const words = searchWords("Тема dark light colors");
    for (const search of ["тёмн", "темная", "dark", "цвет"]) expect(matches(search, words)).toBe(true);
    expect(matches("битрейт", words)).toBe(false);
  });
});

// The tests of `crates/recadra-core/src/language.rs` do the same with a list of their own.
describe("messages of the application", () => {
  beforeEach(() => setLanguage("ru"));

  it("are translated with everything in them", () => {
    expect(said("Track 3")).toBe("Дорожка 3");
    expect(said("a. b.mkv was moved or deleted.")).toBe("Файл a. b.mkv перемещён или удалён.");
    expect(said("The recording has ended. Windows reported error 0x80070070")).toBe(
      "Запись остановлена. Windows сообщает об ошибке 0x80070070",
    );
  });

  it("stay as they are when nobody knows them", () => {
    for (const text of ["", "Access is denied.", "was moved or deleted.", "Отказано в доступе.", ". . {"])
      expect(said(text)).toBe(text);
  });
});
