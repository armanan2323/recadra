/** Checks that the translations are complete and belong to texts that still exist. */
import { readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { FILTERS } from "../lib/filters";
import messages from "./messages.json";
import { RUSSIAN } from "./russian";

const ROOT = resolve(import.meta.dirname, "../../..");

/** The files of a folder with this ending, without those that belong to tests. */
const sources = (folder: string, ending: RegExp): string[] =>
  readdirSync(join(ROOT, folder), { recursive: true, encoding: "utf8" })
    .map((name) => join(folder, name).replaceAll("\\", "/"))
    .filter((name) => ending.test(name) && !/\/(tests|examples|bindings|test)\/|\.test\./.test(name));

const read = (name: string) => readFileSync(join(ROOT, name), "utf8").replaceAll("\r\n", "\n");

const COMMENT = String.raw`\/\/[^\n]*|\/\*[\s\S]*?\*\/`;
const RAW = String.raw`b?r(#*)"([\s\S]*?)"\1`;
const LITERAL = String.raw`b?"((?:[^"\\]|\\[\s\S])*)"`;
const CHARACTER = String.raw`'(?:[^'\\]|\\.[^']*)'`;

/** All texts in the code of the application, without its tests. */
function literals(code: string): string[] {
  const tested = /#\[cfg\(test\)\]\n(?:#\[[^\n]*\]\n)*mod \w+ \{[\s\S]*?\n\}\n?/g;
  const parts = new RegExp([COMMENT, RAW, LITERAL, CHARACTER].join("|"), "g");
  return [...code.replace(tested, "").matchAll(parts)]
    .map((match) => match[3])
    .filter((text) => text !== undefined)
    .map((text) =>
      text
        .replace(/\\\n\s*/g, "")
        .replace(/\\n/g, "\n")
        .replace(/\\(["\\])/g, "$1"),
    );
}

/** The names of values are not the same everywhere, so only their places count. */
const shape = (text: string): string =>
  text
    .replace(/\{\{?\{?[^{}]*\}?\}?\}/g, "{}")
    .replace("0x{}", "{}")
    .replace("{}.{}", "{}");

/** What stands before a reason that has a translation of its own. */
const beginning = (text: string): string => shape(text).replace(/\. \{\}$/, ".");

const RUST = [...sources("crates", /\/src\/.*\.rs$/), ...sources("src-tauri/src", /\.rs$/)].flatMap((file) =>
  literals(read(file)).map((text) => ({ file, text })),
);

/** Sentences that nobody sees in the window. */
const HIDDEN = [
  // The format of a line in the log.
  "{} {level} {}: {}",
];

const gaps = (text: string): string[] =>
  [...text.matchAll(/\{([\p{L}\p{N}]+)\*?\}/gu)].map((match) => match[1] ?? "").sort();

describe("messages of the application", () => {
  it("are all translated", () => {
    expect(RUST.length).toBeGreaterThan(1000);
    const known = new Set(Object.keys(messages).map(shape));
    const isSentence = (text: string) =>
      /^[A-Z{"]/.test(text) && text.includes(" ") && /\.$|: \{\}$/.test(beginning(text));
    const missing = RUST.filter(
      ({ text }) =>
        isSentence(text) &&
        !HIDDEN.includes(text) &&
        !known.has(shape(text)) &&
        !known.has(beginning(text)),
    );
    expect(missing).toEqual([]);
  });

  it("are translated as well when they are names", () => {
    const code = [...sources("crates", /\/src\/.*\.rs$/), ...sources("src-tauri/src", /\.rs$/)].map(read).join("\n");
    const names = [
      ...[...code.matchAll(/\bsaid\("([^"]+)"\)/g)].map((match) => match[1] ?? ""),
      ...[...code.matchAll(/"([^"]+ \(software\))"/g)].map((match) => match[1] ?? ""),
      ...Object.values(FILTERS).map((filter) => filter.label),
    ];
    expect(names.length).toBeGreaterThan(20);
    expect(names.filter((name) => !(name in messages))).toEqual([]);
  });

  it("still exist", () => {
    const written = new Set(RUST.flatMap(({ text }) => [shape(text), beginning(text)]));
    expect(Object.keys(messages).filter((text) => !written.has(shape(text)))).toEqual([]);
  });
});

describe("the translations", () => {
  const all = [...Object.entries(RUSSIAN), ...Object.entries(messages)];

  it("contain the same values as the English texts", () => {
    expect(all.filter(([english, russian]) => gaps(english).join() !== gaps(russian).join())).toEqual([]);
  });

  it("have a translation for every text and no loose ends", () => {
    const wrong = all.filter(
      ([, russian]) => russian.trim() === "" || / {2}| [.,:;?!](\s|$)|["“”]/.test(russian),
    );
    expect(wrong).toEqual([]);
  });

  it("call the same thing the same", () => {
    const texts: Partial<Record<string, string>> = messages;
    const different = Object.entries(RUSSIAN).filter(
      ([english, russian]) => (texts[english] ?? russian) !== russian,
    );
    expect(different).toEqual([]);
  });

  it("are all used", () => {
    // Quotes differ, but the words are the same wherever a text stands in the code.
    const code = sources("ui/src", /\.tsx?$/)
      .filter((name) => !name.includes("/texts/"))
      .map(read)
      .join("\n")
      .replaceAll('\\"', '"');
    const unused = Object.keys(RUSSIAN).filter(
      (text) => !['"', "'", "`"].some((quote) => code.includes(quote + text + quote)),
    );
    expect(unused).toEqual([]);
  });
});
