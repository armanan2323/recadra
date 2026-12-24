import { describe, expect, it } from "vitest";
import { comboOf, isTyping, shownCombo } from "./keys";

const press = (keyCode: number, held: Partial<Record<"ctrl" | "alt" | "shift" | "meta", true>> = {}) => ({
  keyCode,
  ctrlKey: held.ctrl === true,
  altKey: held.alt === true,
  shiftKey: held.shift === true,
  metaKey: held.meta === true,
});

describe("key combinations", () => {
  it("uses the names and order of the application", () => {
    expect(comboOf(press(0x78, { shift: true, ctrl: true }))).toBe("Ctrl+Shift+F9");
    expect(comboOf(press(0x41, { alt: true, ctrl: true, shift: true }))).toBe("Ctrl+Alt+Shift+A");
    expect(comboOf(press(0x60))).toBe("Num0");
    expect(comboOf(press(0xbc, { ctrl: true }))).toBe("Ctrl+Comma");
  });

  it("waits while only modifiers are held", () => {
    expect(comboOf(press(0x11, { ctrl: true }))).toBeNull();
    expect(comboOf(press(0x10, { shift: true }))).toBeNull();
  });

  it("writes combinations for people", () => {
    expect(shownCombo("Ctrl+Comma")).toBe("Ctrl+,");
    expect(shownCombo("Ctrl+Num5")).toBe("Ctrl+Num 5");
    expect(shownCombo("Alt+PageUp")).toBe("Alt+Page Up");
  });
});

describe("typing", () => {
  const element = (html: string) => {
    document.body.innerHTML = html;
    return document.body.firstElementChild;
  };
  it("is only noticed in text fields", () => {
    expect(isTyping(element("<input type=text>"))).toBe(true);
    expect(isTyping(element("<textarea></textarea>"))).toBe(true);
    expect(isTyping(element("<input type=checkbox>"))).toBe(false);
    expect(isTyping(element("<input type=range>"))).toBe(false);
    expect(isTyping(element("<button>x</button>"))).toBe(false);
    expect(isTyping(null)).toBe(false);
  });
});
