/**
 * Writes the licenses of everything that is part of the program into a folder: the Rust
 * components, the packages of the user interface and FFmpeg. It fails if a component has a
 * license that is not in the list below, so that nobody adds one without noticing.
 *
 *   node scripts/collect-licenses.mjs target/package/licenses
 */
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const out = process.argv[2];
if (!out) throw new Error("The folder for the licenses is missing.");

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
function accepted(expression) {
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
function textsIn(folder) {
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

/** One document for many components. The same text appears only once. */
function documentOf(title, components) {
  const refused = components.filter((c) => !accepted(c.license));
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
    const found = textsIn(c.folder);
    for (const text of found) add(c, text);
    if (found.length === 0) without.push(c);
  }
  // These publish no text with the component itself.
  for (const c of without) {
    if (/\bMIT\b/.test(c.license)) {
      add(c, mit(c.authors || `the authors of ${c.name}`));
      continue;
    }
    const same = components.find((o) => o.license === c.license && textsIn(o.folder).length > 0);
    if (!same) throw new Error(`There is no license text for ${c.name} (${c.license}).`);
    for (const text of textsIn(same.folder)) add(c, text);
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

function rustComponents() {
  const options = ["metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"];
  const meta = JSON.parse(execFileSync("cargo", options, { cwd: ROOT, maxBuffer: 1 << 28 }));
  const packages = new Map(meta.packages.map((p) => [p.id, p]));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const waiting = [meta.packages.find((p) => p.name === "rift-studio").id];
  const seen = new Set();
  while (waiting.length > 0) {
    const id = waiting.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    // Without tools for the build and the tests.
    const used = nodes.get(id).deps.filter((d) => d.dep_kinds.some((k) => k.kind === null));
    waiting.push(...used.map((d) => d.pkg));
  }
  return [...seen]
    .map((id) => packages.get(id))
    .filter((p) => p.source)
    .map((p) => ({
      name: p.name,
      version: p.version,
      license: p.license ?? "",
      source: `https://crates.io/crates/${p.name}/${p.version}`,
      authors: p.authors.map((a) => a.replace(/\s*<.*>/, "")).join(", "),
      folder: dirname(p.manifest_path),
    }));
}

function interfaceComponents() {
  const read = (folder) => JSON.parse(readFileSync(join(folder, "package.json"), "utf8"));
  const found = new Map();
  const visit = (name) => {
    if (found.has(name)) return;
    const folder = join(ROOT, "node_modules", name);
    const p = read(folder);
    found.set(name, {
      name,
      version: p.version,
      license: p.license ?? "",
      source: `https://www.npmjs.com/package/${name}/v/${p.version}`,
      authors: typeof p.author === "string" ? p.author.replace(/\s*<.*>/, "") : (p.author?.name ?? ""),
      folder,
    });
    Object.keys(p.dependencies ?? {}).forEach(visit);
  };
  Object.keys(read(ROOT).dependencies).forEach(visit);
  return [...found.values()];
}

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
const { version } = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8"));
const save = (name, text) => writeFileSync(join(out, name), text.replaceAll("\n", "\r\n"));

const rust = rustComponents();
const packages = interfaceComponents();
save("Rust components.txt", documentOf(`Components of Rift Studio ${version} that are written in Rust`, rust));
save("Interface components.txt", documentOf(`Components of the user interface of Rift Studio ${version}`, packages));

const ffmpeg = join(ROOT, "third_party", "ffmpeg");
if (!existsSync(join(ffmpeg, "LICENSE.txt"))) throw new Error("Run scripts/fetch-ffmpeg.ps1 first.");
copyFileSync(join(ffmpeg, "LICENSE.txt"), join(out, "LGPL-3.0.txt"));
copyFileSync(join(ROOT, "assets", "licenses", "GPL-3.0.txt"), join(out, "GPL-3.0.txt"));
const configuration = execFileSync(join(ffmpeg, "bin", "ffmpeg.exe"), ["-hide_banner", "-buildconf"], { encoding: "utf8" });
if (/--enable-(gpl|nonfree)\b/.test(configuration)) throw new Error("This FFmpeg must not be distributed with the program.");
const notice = readFileSync(join(ROOT, "assets", "licenses", "FFmpeg.txt"), "utf8").replaceAll("\r\n", "\n");
save("FFmpeg.txt", `${notice.trimEnd()}\n\nConfiguration of the build\n\n${configuration.replaceAll("\r\n", "\n").trim()}\n`);
copyFileSync(join(ROOT, "assets", "licenses", "WebView2.txt"), join(out, "WebView2.txt"));
save(
  "README.txt",
  `Rift Studio ${version} contains components of other authors.

Rust components.txt        ${rust.length} components with their licenses
Interface components.txt   ${packages.length} components with their licenses
FFmpeg.txt                 FFmpeg, where to get its source code and how to replace it
LGPL-3.0.txt, GPL-3.0.txt  License of FFmpeg
WebView2.txt               Loader for the Microsoft Edge WebView2 runtime
`,
);
console.log(`${rust.length} Rust components, ${packages.length} interface components, FFmpeg`);
