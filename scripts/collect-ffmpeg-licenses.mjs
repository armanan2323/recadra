/**
 * Writes `assets/licenses/FFmpeg libraries.txt`: the licenses of the libraries that are part of
 * the FFmpeg files in the packages. Only needed when scripts/fetch-ffmpeg.ps1 gets another
 * version of FFmpeg.
 *
 *   node scripts/collect-ffmpeg-licenses.mjs
 *
 * The scripts that build FFmpeg name the exact version of every library. The license files of
 * these versions come from the repositories of the libraries, those of Rust crates from
 * crates.io. Nothing that is downloaded is executed. It fails if the build has a library that
 * is not in the tables below, so that a new one gets noticed. Downloads stay in
 * target/ffmpeg-licenses.
 */
import { isUtf8 } from "node:buffer";
import { execFile } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { documentOf, textsIn } from "./licenses.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const TAG = readFileSync(join(ROOT, "scripts", "fetch-ffmpeg.ps1"), "utf8").match(/^\$Tag\s*=\s*'([\w-]+)'/m)[1];
const WORK = join(ROOT, "target", "ffmpeg-licenses", TAG);

/**
 * Build script: name, license and files of a library. Some licenses are only in a comment at
 * the start of a source file. "#" stands for this comment.
 */
const LIBRARIES = {
  "10-mingw": ["mingw-w64 runtime", "ZPL-2.1 and others", "COPYING.MinGW-w64-runtime/COPYING.MinGW-w64-runtime.txt", "mingw-w64-libraries/winpthreads/COPYING"],
  "10-mingw-std-threads": ["mingw-std-threads", "BSD-2-Clause", "LICENSE"],
  "20-libiconv": ["libiconv", "LGPL-2.1-or-later", "COPYING.LIB"],
  "20-zlib": ["zlib", "Zlib", "LICENSE"],
  "25-fribidi": ["FriBidi", "LGPL-2.1-or-later", "COPYING"],
  "25-gmp": ["GMP", "LGPL-3.0-or-later", "COPYING.LESSERv3"],
  "25-libogg": ["libogg", "BSD-3-Clause", "COPYING"],
  "25-libpng": ["libpng", "libpng-2.0", "LICENSE.md"],
  "25-libxml2": ["libxml2", "MIT", "Copyright"],
  "25-openssl": ["OpenSSL", "Apache-2.0", "LICENSE.txt"],
  "25-xz": ["liblzma", "0BSD", "COPYING", "COPYING.0BSD"],
  "45-brotli": ["Brotli", "MIT", "LICENSE"],
  "45-fonts/25-freetype": ["FreeType", "FTL", "docs/FTL.TXT"],
  "45-fonts/35-fontconfig": ["Fontconfig", "HPND-sell-variant and others", "COPYING"],
  "45-fonts/45-harfbuzz": ["HarfBuzz", "MIT-Modern-Variant", "COPYING", "src/ms-use/COPYING"],
  "45-lcms2": ["Little CMS", "MIT", "LICENSE"],
  "45-libffi": ["libffi", "MIT", "LICENSE"],
  "45-libudfread": ["libudfread", "LGPL-2.1-or-later", "COPYING"],
  "45-libvorbis": ["libvorbis", "BSD-3-Clause", "COPYING"],
  "45-opencl": ["OpenCL headers", "Apache-2.0", "LICENSE"],
  "45-opencl#2": ["OpenCL ICD loader", "Apache-2.0", "LICENSE"],
  "45-pcre2": ["PCRE2", "BSD-3-Clause WITH PCRE2-exception", "LICENCE.md"],
  "45-pixman": ["pixman", "MIT", "COPYING"],
  "45-vmaf": ["libvmaf", "BSD-2-Clause-Patent", "LICENSE"],
  "45-zstd": ["Zstandard", "BSD-3-Clause", "LICENSE"],
  "47-vulkan/40-vulkan-headers": ["Vulkan headers", "Apache-2.0 OR MIT", "LICENSE.md", "LICENSES/Apache-2.0.txt"],
  "47-vulkan/45-vulkan-loader": ["Vulkan shim loader", "MIT", "LICENSE"],
  "50-amf": ["AMF headers", "MIT", "LICENSE.txt"],
  "50-aom": ["libaom", "BSD-2-Clause", "LICENSE", "PATENTS", "third_party/fastfeat/LICENSE", "third_party/highway/LICENSE-BSD3", "third_party/libyuv/LICENSE", "third_party/x86inc/LICENSE"],
  "50-chromaprint": ["Chromaprint", "MIT AND LGPL-2.1-or-later", "LICENSE.md", "src/3rdparty/kissfft/COPYING", "src/3rdparty/kissfft/LICENSES/BSD-3-Clause"],
  "50-dav1d": ["dav1d", "BSD-2-Clause", "COPYING"],
  "50-ffnvcodec": ["nv-codec-headers", "MIT", "include/ffnvcodec/nvEncodeAPI.h#"],
  "50-gme": ["Game_Music_Emu", "LGPL-2.1-or-later", "license.txt", "gme/ext/LICENSE"],
  "50-kvazaar": ["Kvazaar", "BSD-3-Clause", "LICENSE", "src/threadwrapper/LICENSE"],
  "50-lcevcdec": ["LCEVCdec", "BSD-3-Clause-Clear", "COPYING", "LICENSE.md", "licenses/fmt/LICENSE", "licenses/nlohmann_json/LICENSE.MIT"],
  "50-libaribb24": ["aribb24", "LGPL-3.0-only", "COPYING"],
  "50-libaribcaption": ["libaribcaption", "MIT", "LICENSE"],
  "50-libbluray": ["libbluray", "LGPL-2.1-or-later", "COPYING"],
  "50-libcurl/40-libpsl": ["libpsl", "MIT", "LICENSE", "src/LICENSE.chromium"],
  "50-libcurl/40-libpsl#2": ["Public Suffix List", "MPL-2.0", "LICENSE"],
  "50-libcurl/40-nghttp2": ["nghttp2", "MIT", "COPYING"],
  "50-libcurl/40-nghttp3": ["nghttp3", "MIT", "COPYING"],
  "50-libcurl/40-ngtcp2": ["ngtcp2", "MIT", "COPYING"],
  "50-libcurl/50-libcurl": ["curl", "curl", "COPYING"],
  "50-libjxl/50-libjxl": ["libjxl", "BSD-3-Clause", "LICENSE", "PATENTS"],
  "50-libmp3lame": ["LAME", "LGPL-2.0-or-later", "COPYING"],
  "50-libopus": ["Opus", "BSD-3-Clause", "COPYING"],
  "50-librist/40-mbedtls": ["Mbed TLS", "Apache-2.0 OR GPL-2.0-or-later", "LICENSE"],
  "50-librist/50-librist": ["librist", "BSD-2-Clause", "COPYING", "contrib/lz4/lz4.c#", "contrib/contrib_cJSON/cjson/cJSON.c#"],
  "50-librsvg/10-glib": ["GLib", "LGPL-2.1-or-later", "LICENSES/LGPL-2.1-or-later.txt"],
  "50-librsvg/20-cairo": ["cairo", "LGPL-2.1-only OR MPL-1.1", "COPYING", "COPYING-LGPL-2.1"],
  "50-librsvg/30-pango": ["Pango", "LGPL-2.0-or-later", "COPYING"],
  "50-librsvg/99-librsvg": ["librsvg", "LGPL-2.1-or-later", "COPYING.LIB"],
  "50-libssh": ["libssh", "LGPL-2.1-or-later", "COPYING"],
  "50-libtheora": ["libtheora", "BSD-3-Clause", "COPYING", "LICENSE"],
  "50-libvpx": ["libvpx", "BSD-3-Clause", "LICENSE", "PATENTS", "third_party/libyuv/LICENSE", "third_party/x86inc/LICENSE"],
  "50-libwebp": ["libwebp", "BSD-3-Clause", "COPYING", "PATENTS"],
  "50-libzmq": ["ZeroMQ", "MPL-2.0", "LICENSE", "external/sha1/license.txt", "external/wepoll/license.txt"],
  "50-onevpl": ["Intel VPL", "MIT", "LICENSE"],
  "50-openapv": ["OpenAPV", "BSD-3-Clause", "LICENSE"],
  "50-opencore-amr": ["OpenCORE AMR", "Apache-2.0", "LICENSE", "opencore/NOTICE"],
  "50-openh264": ["OpenH264", "BSD-2-Clause", "LICENSE"],
  "50-openjpeg": ["OpenJPEG", "BSD-2-Clause", "LICENSE"],
  "50-openmpt": ["libopenmpt", "BSD-3-Clause", "LICENSE", "include/minimp3/LICENSE"],
  "50-rav1e": ["rav1e", "BSD-2-Clause", "LICENSE", "PATENTS"],
  "50-snappy": ["Snappy", "BSD-3-Clause", "COPYING"],
  "50-soxr": ["SoX Resampler", "LGPL-2.1-or-later", "LICENCE", "COPYING.LGPL"],
  "50-srt": ["SRT", "MPL-2.0", "LICENSE"],
  "50-svtav1": ["SVT-AV1", "BSD-3-Clause-Clear", "LICENSE.md", "LICENSE-BSD2.md", "PATENTS.md", "third_party/fastfeat/LICENSE", "third_party/safestringlib/LICENSE"],
  "50-twolame": ["TwoLAME", "LGPL-2.1-or-later", "COPYING"],
  "50-uavs3d": ["uavs3d", "BSD-3-Clause", "COPYING"],
  "50-vaapi/50-libva": ["libva", "MIT", "COPYING"],
  "50-vapoursynth": ["VapourSynth headers", "LGPL-2.1-or-later", "COPYING.LESSER"],
  "50-vvenc": ["VVenC", "BSD-3-Clause-Clear", "LICENSE.txt", "thirdparty/nlohmann_json/LICENSE.MIT", "thirdparty/simde/COPYING"],
};

/** Parts of the libraries above that the build scripts do not name. */
const PARTS = [
  { in: "50-libjxl/50-libjxl", path: "third_party/highway", library: ["Highway", "BSD-3-Clause", "LICENSE-BSD3"] },
  { in: "50-libcurl/40-nghttp3", path: "lib/sfparse", library: ["sfparse", "MIT", "COPYING"] },
  { in: "45-pcre2", path: "deps/sljit", library: ["SLJIT", "BSD-2-Clause", "LICENSE"] },
  { repo: "https://github.com/frida/proxy-libintl.git", commit: "0.5", library: ["proxy-libintl", "LGPL-2.0-or-later", "COPYING"] },
  { repo: "https://github.com/cjlin1/libsvm.git", commit: "v335", library: ["LIBSVM", "BSD-3-Clause", "COPYRIGHT"] },
];

/** Not in these files: tools, other systems, the GPL variant, or only used by avfilter and avdevice. */
const UNUSED = new Set(
  `10-xorg-macros 20-libiconv#2 25-fftw3 45-fonts/50-freetype 45-libsamplerate 45-libunibreak 45-pulseaudio 45-xxhash
  47-vulkan/45-vulkan-loader#2 47-vulkan/50-shaderc 47-vulkan/55-spirv-cross 47-vulkan/60-spirv-headers 50-avisynth
  50-davs2 50-dvd/30-libdvdcss 50-dvd/40-libdvdread 50-dvd/50-libdvdnav 50-fdk-aac 50-ffnvcodec#2 50-ffnvcodec#3
  50-frei0r 50-libass 50-libplacebo 50-lilv/96-lv2 50-lilv/96-serd 50-lilv/96-zix 50-lilv/97-sord 50-lilv/98-sratom
  50-lilv/99-lilv 50-openal 50-rubberband 50-sdl 50-vaapi/30-libpciaccess 50-vaapi/40-libdrm 50-vidstab 50-whisper
  50-x264 50-x265 50-xavs2 50-xvid 50-zimg 50-zvbi`.split(/\s+/),
);

/** Rust programs bring further components: script, their package, its manifest, features in use. */
const RUST = [
  ["50-rav1e", "rav1e", "Cargo.toml", ["scan_fmt"]],
  ["50-librsvg/99-librsvg", "librsvg", "rsvg/Cargo.toml", []],
];

const run = promisify(execFile);
/** Never asks for a login, for example when a repository has disappeared. */
const env = { ...process.env, GIT_TERMINAL_PROMPT: "0", GCM_INTERACTIVE: "never" };
/** A few old texts are not in UTF-8. */
const decode = (bytes) => new TextDecoder(isUtf8(bytes) ? "utf-8" : "windows-1252").decode(bytes);
const git = async (folder, ...args) => {
  const options = { env, maxBuffer: 1 << 28, encoding: "buffer" };
  return decode((await run("git", ["-c", "credential.helper=", "-C", folder, ...args], options)).stdout);
};
const tar = (...args) => run(join(process.env.SystemRoot, "System32", "tar.exe"), args);

async function download(url, file) {
  if (existsSync(file)) return;
  const answer = await fetch(url, { headers: { "User-Agent": "license-collector" } });
  if (!answer.ok) throw new Error(`${url}: ${answer.status}`);
  writeFileSync(file, Buffer.from(await answer.arrayBuffer()));
}

/** Calls the function for all entries, several at the same time. */
async function forEach(list, work) {
  const waiting = [...list];
  const next = async () => {
    while (waiting.length > 0) await work(waiting.shift());
  };
  await Promise.all(Array.from({ length: 12 }, next));
}

/** The comment at the start of a source file without its decoration. */
function firstComment(text) {
  const lines = text.slice(text.indexOf("/*") + 2, text.indexOf("*/")).split("\n");
  return lines.map((l) => l.replace(/^\s*\*? ?/, "").trimEnd()).join("\n").trim();
}

/** A repository at one version, without the contents of its files. */
async function repository(id, repo, commit) {
  const folder = join(WORK, "repositories", id.replace(/[/#]/g, "_"));
  if (existsSync(join(folder, "complete"))) return folder;
  mkdirSync(folder, { recursive: true });
  await run("git", ["init", "--quiet", folder], { env });
  await git(folder, "remote", "add", "origin", repo).catch(() => {});
  await git(folder, "fetch", "--quiet", "--depth", "1", "--filter=blob:none", "--no-tags", "origin", commit);
  await git(folder, "update-ref", "refs/heads/pin", (await git(folder, "rev-parse", "FETCH_HEAD^{commit}")).trim());
  writeFileSync(join(folder, "complete"), "");
  return folder;
}

const unix = (text) => text.replaceAll("\r\n", "\n").trimEnd();

async function libraryAt(id, repo, commit, [name, license, ...files]) {
  const texts = [];
  if (repo.startsWith("https://svn.")) {
    const [, server, path] = repo.match(/^(https:\/\/[^/]+\/p\/[^/]+\/svn)\/(.+)$/);
    mkdirSync(join(WORK, "repositories"), { recursive: true });
    for (const file of files) {
      const local = join(WORK, "repositories", `${id}-${file}`);
      await download(`${server}/!svn/bc/${commit}/${path}/${file}`, local);
      texts.push(unix(readFileSync(local, "utf8")));
    }
  } else {
    const folder = await repository(id, repo, commit);
    for (const file of files) {
      const text = await git(folder, "show", `pin:${file.replace("#", "")}`);
      texts.push(file.endsWith("#") ? firstComment(unix(text)) : unix(text));
    }
  }
  const version = /^[0-9a-f]{40}$/.test(commit) ? commit.slice(0, 12) : commit.replace(/^(openssl-|v(?=\d))/, "");
  return { name, version, license, source: `${repo.replace(/\.git$/, "")} (${commit})`, texts, checked: true };
}

/** All libraries that the build scripts name. */
function pinned() {
  const scripts = join(WORK, "builds", "scripts.d");
  const all = readdirSync(scripts, { recursive: true }).map(String).filter((f) => f.endsWith(".sh"));
  const found = [];
  for (const file of all) {
    const id = relative(scripts, join(scripts, file)).replaceAll("\\", "/").replace(/\.sh$/, "");
    // The window system of Linux.
    if (id.startsWith("45-x11/")) continue;
    const lines = readFileSync(join(scripts, file), "utf8").matchAll(/^SCRIPT_([A-Z0-9_]+)="([^"\n]*)"/gm);
    const value = Object.fromEntries([...lines].map((m) => [m[1], m[2]]));
    for (const n of ["", "2", "3"]) {
      if (value[`REPO${n}`]) found.push({ id: n ? `${id}#${n}` : id, repo: value[`REPO${n}`], commit: value[`COMMIT${n}`] ?? value.REV });
    }
  }
  const unknown = found.filter((l) => !LIBRARIES[l.id] && !UNUSED.has(l.id)).map((l) => l.id);
  const gone = Object.keys(LIBRARIES).filter((id) => !found.some((l) => l.id === id));
  if (unknown.length > 0) throw new Error(`These libraries are not in the tables: ${unknown.join(", ")}`);
  if (gone.length > 0) throw new Error(`The build does not contain these libraries any more: ${gone.join(", ")}`);
  return found.filter((l) => LIBRARIES[l.id]);
}

/** Whether a condition of Cargo is true for the build, which is made for x86_64-pc-windows-gnu. */
function isTrue(condition) {
  if (!condition.startsWith("cfg(")) return condition === "x86_64-pc-windows-gnu";
  const facts = ["windows", "os=windows", "family=windows", "arch=x86_64", "env=gnu", "vendor=pc", "pointer_width=64", "endian=little"];
  const words = condition.slice(3).match(/[(),]|[a-z_]+\s*=\s*"[^"]*"|[a-z_]+/g);
  let at = 0;
  const list = () => {
    const values = [];
    at++;
    while (words[at] !== ")") {
      values.push(one());
      if (words[at] === ",") at++;
    }
    at++;
    return values;
  };
  const one = () => {
    const word = words[at++];
    if (words[at] !== "(") return facts.includes(word.replace(/^target_|[\s"]/g, "").replace(/^has_atomic=.*/, "windows"));
    const values = list();
    return word === "not" ? !values[0] : word === "all" ? values.every(Boolean) : values.some(Boolean);
  };
  return list()[0];
}

/** Names of the components that a manifest needs at run time. */
function dependencies(manifest) {
  const found = [];
  for (const section of manifest.split(/^(?=\[)/m)) {
    const head = section.match(/^\[(?:target\.(?:'([^']+)'|"((?:[^"\\]|\\.)+)"|([\w-]+))\.)?dependencies(?:\.["']?([\w-]+)["']?)?\]/);
    if (!head) continue;
    const target = head[1] ?? head[2]?.replaceAll('\\"', '"') ?? head[3];
    if (target && !isTrue(target)) continue;
    const real = (text) => text.match(/\bpackage\s*=\s*"([^"]+)"/)?.[1];
    if (head[4]) found.push({ name: real(section) ?? head[4], optional: /^optional = true/m.test(section) });
    else {
      // The short form, which only the repositories use.
      for (const entry of section.split(/^(?=[\w-]+(?:\.workspace)?\s*=)/m).slice(1)) {
        found.push({ name: real(entry) ?? entry.match(/^[\w-]+/)[0], optional: /\boptional\s*=\s*true/.test(entry) });
      }
    }
  }
  return found;
}

/** The unpacked source code of a crate: from the cache of Cargo or from crates.io. */
async function crateFolder(name, version) {
  const folder = join(WORK, "crates", `${name}-${version}`);
  if (existsSync(join(folder, "Cargo.toml"))) return folder;
  const file = join(WORK, "crates", `${name}-${version}.crate`);
  mkdirSync(join(WORK, "crates"), { recursive: true });
  const cache = join(process.env.CARGO_HOME ?? join(homedir(), ".cargo"), "registry", "cache");
  const local = (existsSync(cache) ? readdirSync(cache) : [])
    .filter((r) => r.startsWith("index.crates.io"))
    .map((r) => join(cache, r, `${name}-${version}.crate`))
    .find((f) => existsSync(f));
  if (local) copyFileSync(local, file);
  else await download(`https://static.crates.io/crates/${name}/${name}-${version}.crate`, file);
  await tar("-xf", file, "-C", join(WORK, "crates"));
  return folder;
}

/** The Rust components of a library according to its lock file. */
async function crates(id, member, manifest, features) {
  const folder = await repository(id, "", "");
  const lock = (await git(folder, "show", "pin:Cargo.lock")).split("[[package]]").slice(1).map((text) => ({
    name: text.match(/^name = "(.+)"/m)[1],
    version: text.match(/^version = "(.+)"/m)[1],
    source: text.match(/^source = "(.+)"/m)?.[1],
    uses: [...(text.match(/^dependencies = \[([^\]]*)\]/m)?.[1] ?? "").matchAll(/"([^"]+)"/g)].map((m) => m[1].split(" ")),
  }));
  // The lock file has every dependency of any feature or system, the manifest the conditions.
  const next = (from, wanted) =>
    from.uses
      .filter(([name]) => wanted.includes(name))
      .map(([name, version]) => lock.find((p) => p.name === name && (!version || p.version === version)));
  const direct = dependencies(await git(folder, "show", `pin:${manifest}`)).filter((d) => !d.optional || features.includes(d.name));
  const found = new Map();
  let waiting = next(lock.find((p) => p.name === member && !p.source), direct.map((d) => d.name));
  while (waiting.length > 0) {
    const fresh = waiting.filter((p) => p.source && !found.has(`${p.name} ${p.version}`));
    waiting = [];
    for (const p of fresh) found.set(`${p.name} ${p.version}`, null);
    await forEach(fresh, async (p) => {
      // These two only list the functions of Windows.
      if (/^winapi-.+-pc-windows-gnu$/.test(p.name)) return;
      const source = await crateFolder(p.name, p.version);
      const toml = unix(readFileSync(join(source, "Cargo.toml"), "utf8"));
      // Runs in the compiler and is not part of the result, neither is what it needs itself.
      if (/^proc-macro = true/m.test(toml)) return;
      const authors = toml.match(/^authors = \[([^\]]*)\]/m)?.[1] ?? "";
      found.set(`${p.name} ${p.version}`, {
        name: p.name,
        version: p.version,
        license: toml.match(/^license = "(.+)"/m)?.[1] ?? "",
        source: `https://crates.io/crates/${p.name}/${p.version}`,
        authors: [...authors.matchAll(/"([^"<]+?)\s*(?:<[^"]*)?"/g)].map((m) => m[1]).join(", "),
        texts: textsIn(source),
      });
      waiting.push(...next(p, dependencies(toml).map((d) => d.name)));
    });
  }
  return [...found.values()].filter(Boolean);
}

if (!existsSync(join(WORK, "builds", "complete"))) {
  mkdirSync(join(WORK, "builds"), { recursive: true });
  await download(`https://codeload.github.com/BtbN/FFmpeg-Builds/tar.gz/refs/tags/${TAG}`, join(WORK, "builds.tar.gz"));
  await tar("-xf", join(WORK, "builds.tar.gz"), "-C", join(WORK, "builds"), "--strip-components=1");
  writeFileSync(join(WORK, "builds", "complete"), "");
}

const components = [];
await forEach(pinned(), async ({ id, repo, commit }) => {
  components.push(await libraryAt(id, repo, commit, LIBRARIES[id]));
});
await forEach(PARTS, async (part) => {
  let { repo, commit } = part;
  if (part.in) {
    const parent = await repository(part.in, "", "");
    const modules = await git(parent, "show", "pin:.gitmodules");
    repo = modules.split("[submodule").find((m) => m.includes(`path = ${part.path}\n`)).match(/url = (.+)/)[1];
    commit = (await git(parent, "ls-tree", "pin", part.path)).split(/\s+/)[2];
  }
  components.push(await libraryAt(`part-${part.library[0]}`, repo, commit, part.library));
});
const rust = new Map();
for (const program of RUST) {
  for (const c of await crates(...program)) rust.set(`${c.name} ${c.version}`, c);
}
components.push(...rust.values());

const title = `Libraries inside the FFmpeg files of Rift Studio

The folder "ffmpeg" contains five files of FFmpeg: avcodec, avformat, avutil, swresample and
swscale. The libraries below are part of these files or were used to build them. Libraries
that are only in other files of the same build, such as avfilter, are left out. The build and
all of its scripts: https://github.com/BtbN/FFmpeg-Builds/tree/${TAG}

This software is based in part on the work of the Independent JPEG Group.
Portions of this software are copyright (c) 1996-2026 The FreeType Project
(www.freetype.org). All rights reserved.
The runtime libraries of GCC are used under the GCC Runtime Library Exception 3.1.
The Rust components contain the Rust standard library, see "Rust standard library.html".
Licenses with "or" leave the choice to the user. The text of the GPL 3, which the LGPL 3 refers
to, is in GPL-3.0.txt.`;
const document = documentOf(title, components);
writeFileSync(join(ROOT, "assets", "licenses", "FFmpeg libraries.txt"), document);
console.log(`${components.length - rust.size} libraries, ${rust.size} Rust components, ${Math.round(document.length / 1024)} KB`);
