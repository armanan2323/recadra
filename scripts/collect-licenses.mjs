/**
 * Writes the licenses of everything that is part of the program into a folder: Rift Studio
 * itself, the Rust components, the packages of the user interface and FFmpeg. It fails if a
 * component has a license that is not in the list of licenses.mjs, so that nobody adds one
 * without noticing.
 *
 *   node scripts/collect-licenses.mjs target/package/licenses
 */
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { documentOf } from "./licenses.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const out = process.argv[2];
if (!out) throw new Error("The folder for the licenses is missing.");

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
const text = (...path) => readFileSync(join(ROOT, ...path), "utf8").replaceAll("\r\n", "\n");
const notice = text("assets", "licenses", "FFmpeg.txt");
const libraries = text("assets", "licenses", "FFmpeg libraries.txt");
const [, tag] = text("scripts", "fetch-ffmpeg.ps1").match(/^\$Tag\s*=\s*'([\w-]+)'/m);
if (!notice.includes(tag) || !libraries.includes(tag)) {
  throw new Error(`The notices are not for the FFmpeg build ${tag}. See "Licenses" in docs/RELEASE.md.`);
}
save("FFmpeg libraries.txt", libraries);
save("FFmpeg.txt", `${notice.trimEnd()}\n\nConfiguration of the build\n\n${configuration.replaceAll("\r\n", "\n").trim()}\n`);
copyFileSync(join(ROOT, "assets", "licenses", "WebView2.txt"), join(out, "WebView2.txt"));
save("Rift Studio.txt", text("LICENSE"));
const compiler = execFileSync("rustc", ["--print", "sysroot"], { cwd: ROOT, encoding: "utf8" }).trim();
copyFileSync(join(compiler, "share", "doc", "rust", "COPYRIGHT-library.html"), join(out, "Rust standard library.html"));
save(
  "README.txt",
  `Rift Studio ${version} is under the license in "Rift Studio.txt". It contains components of
other authors:

Rust components.txt         ${rust.length} components with their licenses
Rust standard library.html  Part of every program that is written in Rust
Interface components.txt    ${packages.length} components with their licenses
FFmpeg.txt                  FFmpeg, where to get its source code and how to replace it
FFmpeg libraries.txt        Libraries inside FFmpeg with their licenses
LGPL-3.0.txt, GPL-3.0.txt   License of FFmpeg
WebView2.txt                Loader for the Microsoft Edge WebView2 runtime
`,
);
console.log(`${rust.length} Rust components, ${packages.length} interface components, FFmpeg`);
