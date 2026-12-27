import { type Plain, t } from "./text";

/** Names of keys as in `crates/recadra-hotkeys/src/combo.rs`, by virtual key code. */
const NAMED: Partial<Record<number, string>> = {
  0x08: "Backspace",
  0x09: "Tab",
  0x0d: "Enter",
  0x13: "Pause",
  0x1b: "Escape",
  0x20: "Space",
  0x21: "PageUp",
  0x22: "PageDown",
  0x23: "End",
  0x24: "Home",
  0x25: "Left",
  0x26: "Up",
  0x27: "Right",
  0x28: "Down",
  0x2c: "PrintScreen",
  0x2d: "Insert",
  0x2e: "Delete",
  0x6a: "NumMultiply",
  0x6b: "NumAdd",
  0x6d: "NumSubtract",
  0x6e: "NumDecimal",
  0x6f: "NumDivide",
  0x91: "ScrollLock",
  0xb0: "MediaNext",
  0xb1: "MediaPrevious",
  0xb2: "MediaStop",
  0xb3: "MediaPlayPause",
  0xba: "Semicolon",
  0xbb: "Equal",
  0xbc: "Comma",
  0xbd: "Minus",
  0xbe: "Period",
  0xbf: "Slash",
  0xc0: "Backquote",
  0xdb: "BracketLeft",
  0xdc: "Backslash",
  0xdd: "BracketRight",
  0xde: "Quote",
};

function keyName(code: number): string | null {
  if ((code >= 0x30 && code <= 0x39) || (code >= 0x41 && code <= 0x5a)) {
    return String.fromCharCode(code);
  }
  if (code >= 0x70 && code <= 0x87) return `F${code - 0x70 + 1}`;
  if (code >= 0x60 && code <= 0x69) return `Num${code - 0x60}`;
  return NAMED[code] ?? null;
}

type KeyPress = Pick<KeyboardEvent, "ctrlKey" | "altKey" | "shiftKey" | "metaKey" | "keyCode">;

/** Combination such as "Ctrl+Shift+F9", or nothing while only modifiers are held. */
export function comboOf(event: KeyPress): string | null {
  // Global hotkeys are registered with virtual key codes, which only this property has.
  // `code` names the place of a key on an American keyboard instead.
  // eslint-disable-next-line @typescript-eslint/no-deprecated
  const name = keyName(event.keyCode);
  if (!name) return null;
  const parts = [];
  if (event.metaKey) parts.push("Win");
  if (event.ctrlKey) parts.push("Ctrl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  return [...parts, name].join("+");
}

const SHOWN: Partial<Record<string, string>> = {
  Comma: ",",
  Period: ".",
  Semicolon: ";",
  Equal: "=",
  Minus: "-",
  Slash: "/",
  Backslash: "\\",
  Backquote: "`",
  BracketLeft: "[",
  BracketRight: "]",
  Quote: "'",
  Escape: "Esc",
  PageUp: "Page Up",
  PageDown: "Page Down",
  PrintScreen: "Print Screen",
  ScrollLock: "Scroll Lock",
  NumMultiply: "Num *",
  NumAdd: "Num +",
  NumSubtract: "Num -",
  NumDecimal: "Num .",
  NumDivide: "Num /",
};

/** Keys that have another name in another language. */
const WORDS: Partial<Record<string, Plain>> = {
  Space: "Space",
  Left: "Left|key",
  Up: "Up|key",
  Right: "Right|key",
  Down: "Down|key",
  MediaNext: "Next track",
  MediaPrevious: "Previous track",
  MediaStop: "Stop media",
  MediaPlayPause: "Play/pause media",
};

function shownKey(name: string): string {
  const word = WORDS[name];
  return word ? t(word) : (SHOWN[name] ?? name.replace(/^Num(\d)$/, "Num $1"));
}

/** The way a combination is written for people. */
export const shownCombo = (combo: string): string =>
  combo.split("+").map(shownKey).join("+");

/** Whether a key press belongs to a text field and must not start anything else. */
export function isTyping(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable || target instanceof HTMLTextAreaElement) return true;
  if (!(target instanceof HTMLInputElement)) return false;
  return !["checkbox", "radio", "range", "button", "color"].includes(target.type);
}
