# Tools

What it takes to build Rift Studio, and what it is made of.

## On the computer

| What | Where | Why |
|---|---|---|
| Rust target `wasm32-unknown-unknown` | rustup | Builds the example plugin |
| Crates and npm packages | Caches of cargo and npm, `node_modules` | Dependencies, see below |

Nothing needed administrator rights, and no Windows settings were changed.

## In the project folder

None of these belong into version control.

| What | Where | Source and check |
|---|---|---|
| FFmpeg 9.1, LGPL build with shared libraries | `third_party/ffmpeg` | [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds), linked by ffmpeg.org. SHA-256 pinned in `scripts/fetch-ffmpeg.ps1` |
| bindgen 0.73.2, libclang 18.1.1 | `.tools` | crates.io and PyPI. Only needed to create the FFmpeg bindings again |
| NSIS | `target/.tauri` | Downloaded and checked by the Tauri CLI when it builds the installer |

## Main dependencies

Versions are pinned in `Cargo.lock` and `package-lock.json`.

| Package | Version | License | Purpose |
|---|---|---|---|
| tauri | 2.13 | MIT or Apache-2.0 | Window and web view |
| windows | 0.62 | MIT or Apache-2.0 | Windows interfaces, maintained by Microsoft |
| webview2-com | 0.39 | MIT | Interfaces of WebView2 for web pages in scenes. Tauri uses the same version |
| wasmi | 2.0 | MIT or Apache-2.0 | Interpreter for plugins |
| nnnoiseless | 0.5 | BSD-3-Clause | Noise suppression (RNNoise in Rust) |
| rfd | 0.18 | MIT | File windows |
| ts-rs | 12 | MIT | TypeScript types from Rust types |
| image | 0.25 | MIT or Apache-2.0 | Picture files |
| react, zustand, lucide-react | 19.3, 5.1, 1.96 | MIT, MIT, ISC | User interface |
| playwright-core | 1.66 | Apache-2.0 | Controls the program in tests |

TypeScript stays at 6.0 until `typescript-eslint` supports version 7.

## Scripts

| Script | What it does |
|---|---|
| `scripts/fetch-ffmpeg.ps1` | Downloads and checks FFmpeg |
| `scripts/check.ps1` | Every check. `-Fast` without the finished program, `-Hardware` with real devices |
| `scripts/package.ps1` | Installer and portable package |
| `scripts/check-package.ps1` | Installs the package, tests the installed program, uninstalls it |
| `scripts/collect-licenses.mjs` | Licenses of all components, fails for unknown licenses |
| `scripts/collect-ffmpeg-licenses.mjs` | Licenses of the libraries inside FFmpeg, for a new FFmpeg version |
| `scripts/build-example-plugin.ps1` | Example plugin |
| `scripts/generate-bindings.ps1` | FFmpeg bindings for a new FFmpeg version |
