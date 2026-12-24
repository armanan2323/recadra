# Project audit

What the development started with on 2026-12-24.

There was no earlier program or repository to preserve.

## Development computer

| Item | Value |
|---|---|
| OS | Windows 11 Pro, build 26300, x64 |
| CPU | Intel Core i5-12500H, 12 cores / 16 threads |
| RAM | 16 GB |
| GPU 0 | Intel Iris Xe. The built-in display (1920x1080, 144 Hz) is attached to it. |
| GPU 1 | NVIDIA GeForce RTX 3050 Laptop, 4 GB VRAM. No display attached. |
| Camera, sound | One 720p webcam, speakers and microphones of the notebook |

Consequences for the design:

- **Hybrid graphics.** The display belongs to the Intel GPU while NVENC lives on
  the NVIDIA GPU. The compositor cannot assume that the capture adapter and the
  encoder adapter are the same device.
- **Everything in one place.** All build output goes to `target/`, and tools are
  local to the project in `.tools/`.

## Toolchain

| Tool | Version | Notes |
|---|---|---|
| Rust | 1.97.0, `x86_64-pc-windows-msvc` | Includes rustfmt and clippy |
| MSVC | Visual Studio Build Tools 18, toolset 14.51 | |
| Windows SDK | 10.0.26100 | |
| Node.js / npm | 26.13.0 / 12.0.2 | |
| WebView2 runtime | 159.0 | Required at run time. Part of Windows 11. |
| LLVM / libclang | Not installed | Only needed to create the FFmpeg bindings again, which are committed |
| NSIS / WiX | Not installed | The Tauri CLI fetches its own NSIS when it builds an installer |

## FFmpeg

Many FFmpeg packages for Windows are built with `--enable-gpl`. They are under the **GPL 3**
and cannot be part of an application under other terms.

Rift Studio therefore uses a pinned **LGPL** shared build (FFmpeg 9.1) in
`third_party/ffmpeg`. See `docs/ARCHITECTURE_DECISIONS.md` (ADR-004) and
`scripts/fetch-ffmpeg.ps1`.
