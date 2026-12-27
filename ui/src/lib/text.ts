/**
 * Everything that the window says, in the language of the user.
 *
 * Texts are written in English where they are used, and `texts/russian.ts` translates them.
 * Messages of the application arrive in English, too. `texts/messages.json` translates those.
 * `crates/recadra-core/src/language.rs` uses the same list in the same way.
 */
import { Fragment, type ReactNode, createElement } from "react";
import type { Language } from "../bindings/Language";
import messages from "../texts/messages.json";
import { COUNTED, RUSSIAN, SEARCHED, UNITS } from "../texts/russian";

let language: Language = "en";

/** Everything has to be drawn again afterwards. A change of the state does that. */
export function setLanguage(next: Language): void {
  language = next;
  document.documentElement.lang = next;
}

/** For numbers. */
export const locale = (): string => (language === "ru" ? "ru-RU" : "en-US");

/** The names in braces, which a text needs values for. */
type Names<T extends string> = T extends `${string}{${infer Name}}${infer Rest}` ? Name | Names<Rest> : never;
type Values<T extends string, V> = [Names<T>] extends [never] ? [] : [values: Record<Names<T>, V>];

/** What is behind a `|` only tells equal English words apart that differ in Russian. */
export type Text = keyof typeof RUSSIAN;

/** A text without values, for example in a list of choices. */
export type Plain = { [T in Text]: [Names<T>] extends [never] ? T : never }[Text];

const template = (text: Text): string => (language === "ru" ? RUSSIAN[text] : text.replace(/\|.*$/, ""));

/** A text with its values. */
export function t<T extends Text>(text: T, ...[values]: Values<T, string | number>): string {
  const known = (values ?? {}) as Partial<Record<string, string | number>>;
  return template(text).replace(/\{(\w+)\}/g, (all, name: string) => String(known[name] ?? all));
}

/** A text with elements in it, such as a key or an address. */
export function rich<T extends Text>(text: T, elements: Record<Names<T>, ReactNode>): ReactNode {
  const known = elements as Partial<Record<string, ReactNode>>;
  // Every second part is a name.
  return template(text)
    .split(/\{(\w+)\}/)
    .map((part, n) => (n % 2 === 0 ? part : createElement(Fragment, { key: part }, known[part])));
}

const RULES = new Intl.PluralRules("ru");

/** "source" or "sources", as it stands behind a number. */
export function counted(n: number, what: keyof typeof COUNTED): string {
  if (language === "en") return n === 1 ? what : `${what}s`;
  const [one, few, many] = COUNTED[what];
  const rule = RULES.select(n);
  return rule === "one" ? one : rule === "few" ? few : many;
}

/** Those of plugins can be anything. */
export const unitText = (unit: string): string => (language === "ru" ? (UNITS[unit] ?? unit) : unit);

/** Adds what the same words are in Russian, so that a search finds them in both languages. */
export const searchWords = (words: string): string =>
  language === "ru" ? [words, ...words.split(" ").map((word) => SEARCHED[word] ?? "")].join(" ") : words;

interface Pattern {
  /** The words before, between and after the places. */
  words: string[];
  /** Names of the places. Those with a `*` contain a text of the list. */
  places: string[];
  translation: string;
}

const FIXED = new Map<string, string>();
const PATTERNS: Pattern[] = [];
for (const [english, translation] of Object.entries(messages)) {
  const parts = english.split(/\{([\p{L}\p{N}]+\*?)\}/u);
  if (parts.length === 1) FIXED.set(english, translation);
  else {
    const words = parts.filter((_, n) => n % 2 === 0);
    PATTERNS.push({ words, places: parts.filter((_, n) => n % 2 === 1), translation });
  }
}
// The more words are the same, the better.
const wordsOf = ({ words }: Pattern) => words.join("").length;
PATTERNS.sort((a, b) => wordsOf(b) - wordsOf(a));

function fill({ words, places, translation }: Pattern, message: string): string | null {
  const first = words[0] ?? "";
  const last = words.at(-1) ?? "";
  const fits = message.startsWith(first) && message.endsWith(last);
  if (!fits || message.length < first.length + last.length) return null;
  let rest = message.slice(first.length, message.length - last.length);
  const values: string[] = [];
  for (const word of words.slice(1, -1)) {
    const at = rest.indexOf(word);
    if (at < 0) return null;
    values.push(rest.slice(0, at));
    rest = rest.slice(at + word.length);
  }
  values.push(rest);
  if (values.includes("")) return null;
  const known = new Map(
    places.map((place, n) => {
      const value = values[n] ?? "";
      return place.endsWith("*") ? [place.slice(0, -1), translate(value)] : [place, value];
    }),
  );
  return translation.replace(/\{(\w+)\}/g, (all, name: string) => known.get(name) ?? all);
}

function find(message: string): string | null {
  const fixed = FIXED.get(message);
  if (fixed !== undefined) return fixed;
  for (const pattern of PATTERNS) {
    const filled = fill(pattern, message);
    if (filled !== null) return filled;
  }
  return null;
}

function translate(message: string): string {
  const known = find(message);
  if (known !== null) return known;
  // Some consist of several, such as what has happened and why.
  for (let at = message.indexOf(". "); at >= 0; at = message.indexOf(". ", at + 1)) {
    const first = find(message.slice(0, at + 1));
    if (first !== null) return `${first} ${translate(message.slice(at + 1).trimStart())}`;
  }
  return message;
}

/** A message of the application. Those of others, such as Windows, stay as they are. */
export const said = (message: string): string => (language === "ru" ? translate(message) : message);
