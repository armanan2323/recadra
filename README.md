# Recadra

**English** | [Русский](README.ru.md)

Recadra records and streams your screen on Windows 11. You arrange displays, windows,
games, cameras, pictures, videos, web pages and text in scenes, mix the sound of every source,
and record the result or send it to a streaming service.

![Recadra changes scenes, moves a title and records](docs/images/demo.webp)

The core is written in Rust, the interface in TypeScript with React, in a Tauri 2 window.
Recadra is an independent project. It is not related to OBS Studio and does not load
OBS plugins. Up to version 0.2.0 its name was Rift Studio.

## Games on notebooks with two graphics cards

Many gaming notebooks have two graphics cards: a slow one that drives the display, and a fast one
for games. Recadra composes and encodes the recording on the card that drives the display, so
the game can have the fast one for itself. This was measured on a notebook with Intel Iris Xe and
NVIDIA RTX 3050. A test program took the place of a game and filled the NVIDIA card completely:

| Recording on | Frame rate of the test program | Repeated pictures in the recording |
|---|---|---|
| Not recording | 100 | |
| Intel (chosen automatically) | 100 | 2 to 4 % |
| NVIDIA | 90 | 83 % |

Real games were not measured yet. [docs/CAPABILITIES.md](docs/CAPABILITIES.md) has all results.

## Download

Install it with [winget](https://learn.microsoft.com/en-us/windows/package-manager/winget/), which is
part of Windows 11. Open the terminal and run:

```powershell
winget install Recadra.Recadra
```

Or get a file from the [latest release](https://github.com/armanan2323/recadra/releases/latest). New
versions appear there first.

| File | |
|---|---|
| `Recadra-<version>-setup.exe` | Installs for your Windows user, without administrator rights |
| `Recadra-<version>-portable.zip` | Runs from any folder and keeps its data there |

You need Windows 11 on a 64-bit Intel or AMD processor.

If you have used Rift Studio, Recadra copies your settings, scenes and stream keys at its first
start. [The user guide](docs/USER_GUIDE.md#coming-from-rift-studio) says more.

The files are not signed, so Windows warns before the first start. Choose "More info" and "Run
anyway". To check that your download is complete and unchanged, compare the result of this
command with `SHA256SUMS.txt` of the release:

```powershell
Get-FileHash .\Recadra-*
```

## What works

- Scenes with displays, windows, fullscreen games, cameras, pictures, videos, web pages, text
  and colors
- Position, size, crop, rotation and alignment with the mouse, the keyboard or as numbers
- Audio mixer with levels, filters, monitoring, sync offset and up to six tracks
- Recording to MKV, MP4 and MOV with pause, and repair of interrupted files
- Replay: a key saves the last 5 to 300 seconds, after something has happened
- Clips from recordings, also vertical ones for TikTok and YouTube Shorts
- Encoding on NVIDIA and Intel graphics cards, and in software without them
- Streaming over RTMP and RTMPS to one or two services at the same time, with automatic
  reconnection. The addresses of YouTube and Twitch are built in
- Transitions, global hotkeys, profiles, scene collections, import and export
- Audio plugins in a WebAssembly sandbox
- Log, performance counters and a report without private data
- Interface in English and Russian

There are no accounts, no usage statistics and no uploads. Recadra only uses the network when
you start a stream or add a web page to a scene.

## Clips for TikTok and YouTube Shorts

Open a recording, choose the seconds that are worth showing and the part of the picture. Recadra
creates a vertical video next to the recording, which itself stays as it is.

![A frame marks the part of a recording that a vertical clip will show](docs/images/clip.png)

## What to expect

This is an early version. It has many automated tests, but so far it has only been used on one
notebook with Intel and NVIDIA graphics. AMD encoders, HDR, more than one display and public
streaming services are not tested, and web pages have no sound.

[docs/FEATURE_MATRIX.md](docs/FEATURE_MATRIX.md) lists every feature with its tests.
[docs/KNOWN_LIMITATIONS.md](docs/KNOWN_LIMITATIONS.md) says what does not work. If something else
goes wrong, [open an issue](https://github.com/armanan2323/recadra/issues/new/choose) and add
the text from Tools > Diagnostics report. Questions and ideas are welcome in the
[discussions](https://github.com/armanan2323/recadra/discussions).

## Using it

- [User guide](docs/USER_GUIDE.md)
- [Troubleshooting](docs/TROUBLESHOOTING.md)
- [Security, privacy and network](docs/SECURITY_AND_PRIVACY.md)
- [Changes in each version](CHANGELOG.md)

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
- Texts are English in the code. Their Russian translation is in [ui/src/texts](ui/src/texts), and the
  tests name what is missing there.
- [Implementation plan](docs/IMPLEMENTATION_PLAN.md), [audit](docs/PROJECT_AUDIT.md) and
  [tools](docs/TOOLING.md)

## License

Recadra is under the [MIT License](LICENSE).

The packages contain unchanged libraries of [FFmpeg](https://ffmpeg.org) under the LGPL 3 and
components of other authors. Their licenses are in the folder `licenses` next to the program.
H.264, HEVC and AAC are covered by patents in some countries. The licenses here do not include
them.
