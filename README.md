# Rift Studio

Rift Studio records and streams your screen on Windows 11. You arrange displays, windows,
cameras, pictures, videos, web pages and text in scenes, mix the sound of every source, and
record the result or send it to a streaming service.

The core is written in Rust, the interface in TypeScript with React, in a Tauri 2 window.
Rift Studio is an independent project. It is not related to OBS Studio and does not load
OBS plugins.

## What works

- Scenes with displays, windows, fullscreen games, cameras, pictures, videos, web pages, text
  and colors
- Position, size, crop, rotation and alignment with the mouse, the keyboard or as numbers
- Audio mixer with levels, filters, monitoring, sync offset and up to six tracks
- Recording to MKV, MP4 and MOV with pause, and repair of interrupted files
- Encoding on NVIDIA and Intel graphics cards, and in software without them
- Streaming over RTMP and RTMPS with automatic reconnection
- Transitions, global hotkeys, profiles, scene collections, import and export
- Audio plugins in a WebAssembly sandbox
- Log, performance counters and a report without private data

[docs/FEATURE_MATRIX.md](docs/FEATURE_MATRIX.md) lists every feature with its tests.
[docs/KNOWN_LIMITATIONS.md](docs/KNOWN_LIMITATIONS.md) says what does not work.

## Using it

- [User guide](docs/USER_GUIDE.md)
- [Troubleshooting](docs/TROUBLESHOOTING.md)
- [Security, privacy and network](docs/SECURITY_AND_PRIVACY.md)

## Building it

You need Windows 11, [Rust](https://rustup.rs) 1.92 or newer with the Visual Studio C++ build
tools, and [Node.js](https://nodejs.org) 22.18 or newer. Run these commands in the project
folder. The second one downloads the FFmpeg libraries and checks them.

```powershell
npm ci
```

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-ffmpeg.ps1
```

Start the program for development:

```powershell
npx tauri dev
```

Check everything (format, lints, all tests, the finished program):

```powershell
npm run check
```

Build the installer and the portable package into `target/package`:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/package.ps1
```

[docs/RELEASE.md](docs/RELEASE.md) describes releases, signing and license duties.

## For developers

- [Architecture decisions](docs/ARCHITECTURE_DECISIONS.md)
- [Capture and encoding on real devices](docs/CAPABILITIES.md)
- [Plugins](docs/PLUGINS.md)
- [Implementation plan](docs/IMPLEMENTATION_PLAN.md), [audit](docs/PROJECT_AUDIT.md) and
  [tools](docs/TOOLING.md)

## License

The owner of this project has not chosen a license yet. Until then, nobody else may use the
source code. The licenses of the components in it are collected by
`scripts/collect-licenses.mjs`.
