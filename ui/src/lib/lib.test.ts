import { beforeEach, describe, expect, it } from "vitest";
import { load } from "../state/app";
import { sampleSnapshot } from "../test/sample";
import { pageAddress } from "./address";
import { exampleName } from "./filename";
import { FADER_TOP_DB, SILENT_DB, faderPosition, faderVolume } from "./fader";
import {
  bytes,
  count,
  dateTime,
  decibels,
  duration,
  fileName,
  fps,
  kbps,
  roughTime,
  seconds,
} from "./format";
import { hotkeyActions, sameAction } from "./hotkeys";

describe("texts", () => {
  it("shows durations and sizes", () => {
    expect(duration(0)).toBe("00:00");
    expect(duration(65_900)).toBe("01:05");
    expect(duration(3_723_000)).toBe("1:02:03");
    expect([5, 60, 95].map(seconds)).toEqual(["5\u00a0s", "1:00\u00a0min", "1:35\u00a0min"]);
    expect(bytes(512)).toBe("512\u00a0bytes");
    expect(bytes(1536)).toBe("1.50\u00a0KB");
    expect(bytes(200 * 1024 ** 3)).toBe("200\u00a0GB");
    expect(kbps(6000)).toBe("6,000\u00a0kbit/s");
    expect(kbps(12_500)).toBe("12.5\u00a0Mbit/s");
    expect(roughTime(30)).toBe("about 1 minute");
    expect(roughTime(7200)).toBe("about 2 hours");
    expect(count(1, "frame")).toBe("1\u00a0frame");
    expect(count(2, "frame")).toBe("2\u00a0frames");
    expect(fps({ num: 60_000, den: 1001 })).toBe("59.94");
    expect(dateTime("2026-12-24T14:44:25")).toBe("2026-12-24 14:44");
    expect(dateTime("never")).toBe("never");
    expect(fileName("D:\\Videos\\a b.mkv")).toBe("a b.mkv");
    expect(decibels(SILENT_DB)).toBe("Off");
    expect(decibels(-6)).toBe("−6.0\u00a0dB");
  });
});

describe("addresses of pages", () => {
  it("completes what the user has typed", () => {
    expect(pageAddress(" https://example.com/overlay?key=1#a ")).toBe("https://example.com/overlay?key=1#a");
    expect(pageAddress("HTTP://example.com")).toBe("http://example.com");
    expect(pageAddress("example.com/a?next=http://a.b")).toBe("https://example.com/a?next=http://a.b");
    expect(pageAddress("example.com:8443/alerts")).toBe("https://example.com:8443/alerts");
    expect(pageAddress("localhost:3000")).toBe("http://localhost:3000");
    expect(pageAddress("192.168.1.20/clock")).toBe("http://192.168.1.20/clock");
  });

  it("refuses everything that is not a web page", () => {
    for (const text of ["", "  ", "C:\\overlay.html", "c:/overlay.html", "file:///C:/overlay.html"])
      expect(pageAddress(text)).toBeNull();
    for (const text of ["javascript:alert(1)", "about:blank", "mailto:a@b.c", "two words", "https://"])
      expect(pageAddress(text)).toBeNull();
  });
});

describe("fader", () => {
  it("covers silence to the loudest volume", () => {
    expect(faderPosition(SILENT_DB)).toBe(0);
    expect(faderPosition(FADER_TOP_DB)).toBe(1);
    expect(faderVolume(0)).toBe(SILENT_DB);
    expect(faderVolume(1)).toBe(FADER_TOP_DB);
  });

  it("returns to the same volume", () => {
    for (const db of [-60, -40.5, -20, -6, -0.5, 0, 3]) {
      expect(faderVolume(faderPosition(db))).toBeCloseTo(db, 1);
    }
  });
});

describe("file names", () => {
  beforeEach(() => load(sampleSnapshot()));
  const { profile } = sampleSnapshot().profile;

  it("fills in the fields", () => {
    expect(exampleName("{scene} {resolution} {fps}", profile)).toEqual({ name: "Desktop 1920x1080 60" });
    expect(exampleName("a:b", profile)).toEqual({ name: "a_b" });
  });

  it("explains mistakes", () => {
    expect(exampleName(" ", profile)).toEqual({ problem: "Enter a file name pattern." });
    expect(exampleName("{nope}", profile)).toEqual({ problem: "There is no field {nope}." });
    expect(exampleName("{date", profile)).toEqual({ problem: "A curly bracket has no counterpart." });
  });
});

describe("hotkey actions", () => {
  it("offers scenes and everything that can be heard", () => {
    const labels = hotkeyActions(sampleSnapshot().scenes.collection).flatMap((g) =>
      g.actions.map((a) => a.label),
    );
    expect(labels).toContain("Show Break");
    expect(labels).toContain("Mute or unmute Microphone");
    expect(labels).not.toContain("Mute Title");
  });

  it("compares actions by content", () => {
    expect(sameAction({ type: "mute", source: "a" }, { source: "a", type: "mute" })).toBe(true);
    expect(sameAction({ type: "mute", source: "a" }, { type: "mute", source: "b" })).toBe(false);
  });
});
