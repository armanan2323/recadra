/** What the two scripts for licenses have in common. */
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";

/** Licenses that allow a distribution under other terms as a whole. */
const ACCEPTED = new Set([
  "0BSD",
  "Apache-2.0",
  "Apache-2.0 WITH LLVM-exception",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "BSL-1.0",
  "CC0-1.0",
  "ISC",
  "MIT",
  "MIT-0",
  "MPL-2.0",
  "Unicode-3.0",
  "Unlicense",
  "Zlib",
]);

/** Whether a license expression can be fulfilled with accepted licenses. */
export function accepted(expression) {
  const words = expression.replaceAll("/", " OR ").match(/\(|\)|\bOR\b|\bAND\b|[^()\s]+(?: WITH [^()\s]+)?/g) ?? [];
  let at = 0;
  const one = () => {
    const word = words[at++];
    if (word !== "(") return ACCEPTED.has(word);
    const inside = any();
    at++;
    return inside;
  };
  const all = () => {
    let good = one();
    while (words[at] === "AND") {
      at++;
      good = one() && good;
    }
    return good;
  };
  const any = () => {
    let good = all();
    while (words[at] === "OR") {
      at++;
      good = all() || good;
    }
    return good;
  };
  return words.length > 0 && any();
}

const TEXT_FILE = /^(licen[cs]es?|copying|notice|unlicense|copyright)([-_. ].*)?$/i;

/** All license texts in the folder of a component. */
export function textsIn(folder) {
  const files = readdirSync(folder)
    .filter((name) => TEXT_FILE.test(name))
    .map((name) => join(folder, name));
  return files
    .flatMap((f) => (statSync(f).isDirectory() ? readdirSync(f).map((name) => join(f, name)) : [f]))
    .filter((f) => statSync(f).isFile())
    .map((f) => readFileSync(f, "utf8").replaceAll("\r\n", "\n").trimEnd());
}

const mit = (holder) => `MIT License

Copyright (c) ${holder}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`;

const LINE = "=".repeat(88);
const textsOf = (c) => c.texts ?? textsIn(c.folder);

/**
 * One document for many components. The same text appears only once. A component has its texts
 * or a folder with them. `checked` components need no license from the list above.
 */
export function documentOf(title, components) {
  const refused = components.filter((c) => !c.checked && !accepted(c.license));
  if (refused.length > 0) {
    throw new Error(`Check these licenses: ${refused.map((c) => `${c.name} (${c.license})`).join(", ")}`);
  }
  components.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
  const texts = new Map();
  const add = (component, text) => {
    const key = text.replace(/\s+/g, " ").trim();
    const entry = texts.get(key) ?? { text, names: [] };
    entry.names.push(`${component.name} ${component.version}`);
    texts.set(key, entry);
  };
  const without = [];
  for (const c of components) {
    const found = textsOf(c);
    for (const text of found) add(c, text);
    if (found.length === 0) without.push(c);
  }
  // These publish no text with the component itself.
  for (const c of without) {
    if (/\bMIT\b/.test(c.license)) {
      add(c, mit(c.authors || `the authors of ${c.name}`));
      continue;
    }
    const same = components.find((o) => o.license === c.license && textsOf(o).length > 0);
    if (!same) throw new Error(`There is no license text for ${c.name} (${c.license}).`);
    for (const text of textsOf(same)) add(c, text);
  }
  const width = Math.max(...components.map((c) => c.name.length + c.version.length)) + 3;
  const list = components.map((c) => {
    const name = `${c.name} ${c.version}`;
    return `${name.padEnd(width)}${c.license}\n${" ".repeat(width)}${c.source}`;
  });
  const parts = [...texts.values()].map(({ text, names }) => `${LINE}\n${wrap(names.join(", "))}\n${LINE}\n\n${text}\n`);
  return `${title}\n\n${list.join("\n")}\n\n${parts.join("\n")}`;
}

/** Breaks a list into lines. */
function wrap(text, width = 88) {
  const lines = [""];
  for (const word of text.split(" ")) {
    if (lines.at(-1).length + word.length >= width) lines.push("");
    lines.push(`${lines.pop()}${word} `);
  }
  return lines.map((l) => l.trimEnd()).join("\n");
}
