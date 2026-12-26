import { describe, expect, it } from "vitest";
import {
  cropOf,
  firstPart,
  lengthOf,
  moved,
  parseTime,
  pictureAddress,
  preciseTime,
  revealed,
  withEnd,
  withStart,
  zoomed,
} from "./clip";

const HOUR = 3_600_000;

describe("the chosen part", () => {
  it("is a short recording as a whole or the beginning of a long one", () => {
    expect(firstPart(12_340)).toEqual({ start: 0, end: 12_340 });
    expect(firstPart(HOUR)).toEqual({ start: 0, end: 30_000 });
  });

  it("keeps its other end while there is room", () => {
    const part = { start: 10_000, end: 20_000 };
    expect(withStart(part, 12_000, HOUR)).toEqual({ start: 12_000, end: 20_000 });
    expect(withEnd(part, 12_000, HOUR)).toEqual({ start: 10_000, end: 12_000 });
  });

  it("keeps its length when one end passes the other", () => {
    const part = { start: 10_000, end: 20_000 };
    expect(withStart(part, 50_000, HOUR)).toEqual({ start: 50_000, end: 60_000 });
    expect(withEnd(part, 5000, HOUR)).toEqual({ start: 0, end: 5000 });
    expect(withEnd({ start: 30_000, end: 40_000 }, 25_000, HOUR)).toEqual({
      start: 15_000,
      end: 25_000,
    });
  });

  it("stays inside the recording", () => {
    const part = { start: 1000, end: 2000 };
    expect(withStart(part, -500, 5000)).toEqual({ start: 0, end: 2000 });
    expect(withStart(part, 9000, 5000)).toEqual({ start: 4900, end: 5000 });
    expect(withEnd(part, 9000, 5000)).toEqual({ start: 1000, end: 5000 });
    expect(withEnd(part, 0, 5000)).toEqual({ start: 0, end: 100 });
  });
});

describe("the view", () => {
  it("keeps the time under the pointer in its place", () => {
    const view = zoomed({ start: 0, end: HOUR }, 0.5, HOUR / 4, HOUR);
    expect(view).toEqual({ start: HOUR / 8, end: HOUR / 8 + HOUR / 2 });
  });

  it("never shows more than the recording or less than two seconds", () => {
    expect(zoomed({ start: 1000, end: 4000 }, 100, 2000, 5000)).toEqual({ start: 0, end: 5000 });
    expect(lengthOf(zoomed({ start: 0, end: 5000 }, 0.01, 2000, 5000))).toBe(2000);
    expect(zoomed({ start: 0, end: 900 }, 0.5, 300, 900)).toEqual({ start: 0, end: 900 });
  });

  it("follows a time that leaves it", () => {
    const view = { start: 10_000, end: 20_000 };
    expect(revealed(view, 15_000, HOUR)).toBe(view);
    expect(revealed(view, 4000, HOUR)).toEqual({ start: 4000, end: 14_000 });
    expect(revealed(view, 21_000, HOUR)).toEqual({ start: 11_000, end: 21_000 });
    expect(moved(view, -50_000, HOUR)).toEqual({ start: 0, end: 10_000 });
  });
});

describe("the vertical part of a picture", () => {
  it("moves from side to side in a wide picture", () => {
    const size = { width: 1920, height: 1080 };
    const left = cropOf(size, 0);
    expect(left.axis).toBe("x");
    expect(left.width).toBeCloseTo(0.3164, 4);
    expect([left.left, left.height]).toEqual([0, 1]);
    const right = cropOf(size, 1);
    expect(right.left + right.width).toBeCloseTo(1);
  });

  it("moves up and down in a picture that is taller than a phone", () => {
    const crop = cropOf({ width: 400, height: 1000 }, 1);
    expect([crop.axis, crop.width]).toEqual(["y", 1]);
    expect(crop.top + crop.height).toBeCloseTo(1);
  });
});

describe("times", () => {
  it("are shown and understood with hundredths", () => {
    const pairs: [number, string][] = [
      [0, "0:00.00"],
      [83_450, "1:23.45"],
      [3_723_500, "1:02:03.50"],
    ];
    for (const [ms, text] of pairs) {
      expect(preciseTime(ms)).toBe(text);
      expect(parseTime(text)).toBe(ms);
    }
    expect(preciseTime(59_999)).toBe("1:00.00");
  });

  it("can be typed in several ways", () => {
    expect(parseTime(" 83,4 ")).toBe(83_400);
    expect(parseTime("90")).toBe(90_000);
    expect(parseTime("2:5.")).toBe(125_000);
    for (const text of ["", ":", "1:2:3:4", "abc", "-5", "1.5:20"]) {
      expect(parseTime(text), text).toBeNull();
    }
  });

  it("are whole numbers in addresses", () => {
    expect(pictureAddress("a", 1234.6, 90)).toBe("http://recording.localhost/a?at=1235&height=90");
    expect(pictureAddress("a", -1, 540, true)).toBe(
      "http://recording.localhost/a?at=0&height=540&exact=1",
    );
  });
});
