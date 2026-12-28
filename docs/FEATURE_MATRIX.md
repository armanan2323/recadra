# Feature matrix

Version 0.6.0, 2026-12-28. **Tested** means that an automated test uses the real implementation
and checks its result. **Implemented** means that it works but at least one important part was
only checked by hand or could not be checked here.

Tests are named by their place: *app* is `crates/recadra-app/tests`, *program* is `tests/e2e`,
which drives the finished program with mouse and keyboard, *ui* is `ui/src/**/*.test.tsx`,
and other names are crates without `recadra-`. *Devices* are tests with real hardware
(`scripts/check.ps1 -Hardware`).

## Application and interface

| Feature | Status | Backend | UI | Automated test | Manual verification | Limitations |
|---|---|---|---|---|---|---|
| Workspace with scenes, sources, preview, mixer, controls, status | Tested | app | `panels/` | program `window`, `scenes` | Yes | |
| Dark and light theme | Tested | app | `tokens.css` | ui theme | Both, all windows | |
| English and Russian, changed at once | Tested | core `language` | `lib/text.ts`, `texts/` | core, ui `texts` and `leftovers`, program `language` | All windows | Log and report are in English |
| Resizable panels, 940 x 600 and larger | Tested | app | `Splitter` | program `window` in three sizes | Also at 150 % scaling | |
| Keyboard, focus, names for screen readers | Tested | | all controls | program `window` checks every page | Yes | Not tried with a screen reader |
| Searchable settings with explanations of wrong values | Tested | project | `settings/` | program `settings`, ui | Yes | |
| Questions before anything is lost | Tested | app | `Messages` | ui, program | Yes | |
| Setup assistant | Tested | app | `Welcome` | program `scenes`, ui | Yes | |
| Status of recording, stream, frames, devices and disk | Tested | engine, app | `StatusBar`, `Session` | program `recording`, `streaming` | Yes | |
| Undo and redo | Tested | app | Edit menu | app | Yes | Scenes and sources only |
| Window comes back after a crash of the web view | Tested | `src-tauri` | | program `window` | | |

## Scenes and sources

| Feature | Status | Backend | UI | Automated test | Manual verification | Limitations |
|---|---|---|---|---|---|---|
| Scenes: create, rename, duplicate, order, delete | Tested | scenes | `ScenesPanel` | scenes, program `scenes` | Yes | |
| Sources: add, remove, rename, order, hide, lock, duplicate, mute | Tested | scenes | `SourcesPanel` | scenes, program `scenes` | Yes | |
| Position, scale, crop, rotation, bounds, alignment, fit, fill | Tested | scenes, video | `Stage`, `PositionForm` | Shared values in Rust and TypeScript, pixels in video, program | Yes | |
| Display | Tested | capture | `SourceForm` | Devices, both methods | Yes | One SDR display was available |
| Window | Tested | capture | `SourceForm` | Devices: resize, close, reopen | Yes | |
| Game | Tested | capture | `SourceForm` | Devices, with a fullscreen test window | | No real game was tried. No injection |
| Camera | Tested | capture | `SourceForm` | Devices | Yes | One 720p webcam was available |
| Image | Tested | capture | `SourceForm` | capture, program `files` | Yes | |
| Media file | Tested | engine | `SourceForm` | engine: sync, pause, position, repeat | Yes | |
| Text, color | Tested | video | `SourceForm` | video, engine, program | Yes | |
| Microphone, desktop audio | Tested | audio | `SoundForm` | Devices, timing of played sound | Yes | |
| Browser (web pages) | Tested | capture | `SourceForm` | capture: transparency, new settings, failures, crashes; program `pages`: preview, recording, minimized window, hostile page | Yes | No sound, no clicks. Only pages of a local server were tried |
| Missing files and devices, choosing a new file | Tested | engine | `SourceForm` | engine, program `files` | Yes | |

## Capture

| Feature | Status | Backend | UI | Automated test | Manual verification | Limitations |
|---|---|---|---|---|---|---|
| List of displays and windows | Tested | devices | `pickers` | Devices | Yes | |
| Scaling and several monitors | Implemented | devices, capture | | Real pixels are compared on one display | 150 % interface scaling | Several monitors untested |
| Mouse pointer on or off | Implemented | capture | `SourceForm` | Shapes of pointers | Yes | |
| Own window left out of display captures | Implemented | app | Settings > General | | Yes | |
| Closed windows, new sizes, lost devices | Tested | capture | Status of the source | Devices | | Unplugging a monitor untested |

## Audio

| Feature | Status | Backend | UI | Automated test | Manual verification | Limitations |
|---|---|---|---|---|---|---|
| Volume, mute, balance, mono | Tested | audio | `Mixer`, `SoundForm` | audio | Yes | |
| Peak and average level, clipping | Tested | audio | `Meter` | audio | Yes | |
| Sample rate and channels | Tested | audio | Settings > Audio | audio | | Surround not heard on real speakers |
| Monitoring with chosen device, no echo | Implemented | audio | `Mixer` | Choice of devices | Yes | About 25 ms late |
| Gain, gate, compressor, limiter, expander, high-pass | Tested | audio | `FiltersForm` | audio, measured with signals | Yes | |
| Noise suppression | Tested | audio | `FiltersForm` | audio, measured with noise | Yes | Not a studio tool |
| Different clocks of devices | Tested | audio | | audio with drift and jitter, devices | | |
| Sync offset, delay of filters | Tested | audio | `SoundForm` | audio, exact to the sample | | |
| Six tracks | Tested | audio, encoding | Settings | audio, encoding | | |

## Recording

| Feature | Status | Backend | UI | Automated test | Manual verification | Limitations |
|---|---|---|---|---|---|---|
| Start, pause, continue, stop | Tested | engine, encoding | `Transport` | engine, program `recording` | Yes | |
| Folder, file name, format, size, rate, quality, encoder, tracks | Tested | project, encoding | Settings > Recording | project, encoding | Yes | |
| MKV, MP4, MOV that can be played | Tested | encoding | | Every file is decoded with FFmpeg | Yes | No AV1 in MOV |
| Picture and sound in sync | Tested | engine | | engine: below one frame | | |
| MKV to MP4 without encoding | Tested | encoding | `Recordings` | encoding, program | Yes | |
| Full disk, write errors, slow disk | Tested | encoding | Messages | encoding with a simulated disk | | |
| Interrupted recordings | Tested | encoding, app | `Recordings` | Program is ended by force, file is repaired | Yes | One or two seconds are lost |
| Saved when the window closes or Windows shuts down | Tested | app | Question | program `recording` | | |
| Screenshots | Tested | engine | `Transport` | engine, program | Yes | |
| Replay: keep the last seconds, save them with a button or a key | Tested | encoding, engine | `Transport`, `Session` | encoding, engine, app, ui, program `replay`; Devices: with NVIDIA and Intel encoders | | Not tried in a real game |
| Replay next to a recording, changed length, limit of memory, full disk | Tested | encoding, engine | Settings > Recording | encoding, engine, program `replay` | | |
| Clips: a part of a recording as a new file | Tested | encoding, app | `Clip` | encoding, app, ui, program `clips`; Devices: with NVIDIA and Intel encoders | | One part, no editing |
| Vertical clips: a chosen part, or everything in front of a blurred copy | Tested | encoding | `Clip` | encoding compares pixels, program `clips` | | The part does not move. Not uploaded to a real service |
| Clips without encoding | Tested | encoding | `Clip` | encoding, program `clips` | | Begin at a keyframe |
| Playing recordings in the window | Tested | app | `Clip` | app, ui, program `clips` | | Unknown formats as single pictures |
| Sounds that tell what a key has done | Tested | app | Settings > General | app; Devices: captured from the speakers | | |

## Encoding

| Feature | Status | Backend | UI | Automated test | Manual verification | Limitations |
|---|---|---|---|---|---|---|
| Test of every encoder before it is offered | Tested | encoding | Settings > Encoders | Devices | Yes | |
| Graphics card of the display and its encoder as automatic choice | Tested | video, app | Settings > Advanced, Recording | video, encoding, app; Devices: with both cards | Yes, while a test program filled the other card | Only a notebook with Intel and NVIDIA was available |
| NVIDIA H.264, HEVC | Tested | encoding | Settings | Devices: encoded and decoded | Yes | AV1 needs a newer card |
| Intel H.264, HEVC | Tested | encoding | Settings | Devices: encoded and decoded | Yes | AV1 needs a newer card |
| AMD H.264, HEVC, AV1 | Implemented | encoding | Settings | Only that they are not offered here | | No AMD card was available |
| Software: OpenH264, Windows, SVT-AV1 | Tested | encoding | Settings | Devices, encoding | Yes | No software HEVC |
| Next encoder when one fails | Tested | encoding | Notice | encoding | | |
| Presets, constant and variable bit rate, quality | Tested | encoding | Settings | encoding | | |

## Streaming

| Feature | Status | Backend | UI | Automated test | Manual verification | Limitations |
|---|---|---|---|---|---|---|
| RTMP | Tested | streaming | `Session` | streaming, program: received file is decoded | | Local server |
| RTMPS with checked certificates | Tested | streaming | | streaming | | Local server |
| Stream key in the Credential Manager | Tested | streaming | Settings > Streaming | streaming, program searches all files for it | Yes | |
| Choice of the service, page with its key | Tested | streaming, app | Settings > Streaming | streaming, app: no other page can be opened; ui; program `settings` | The settings, but not the page in the browser | YouTube and Twitch only |
| Status, bit rate, dropped frames, attempts, duration | Tested | streaming | `Session` | streaming, program | Yes | |
| Reconnection with growing pauses, "Connect now" | Tested | streaming | `Session` | streaming, program | Yes | |
| Two servers at the same time | Tested | streaming, app | Settings > Streaming, `Session` | streaming: the same data for both, one interrupted, refused or given up; app; ui; program `streaming` | | Local servers |
| Explanations without secrets | Tested | streaming | Notices | streaming | | |
| AV1 stream | Tested | streaming | Settings | streaming | | Few services accept it |
| HEVC stream | Implemented | streaming | Settings | | | Untested |
| Public service | Implemented | | | | | Needs an account of the user |

## Filters, transitions, hotkeys

| Feature | Status | Backend | UI | Automated test | Manual verification | Limitations |
|---|---|---|---|---|---|---|
| Cut, fade, fade through a color | Tested | video, engine | `Session` | video, engine | Yes | |
| Chroma key, color correction, sharpen | Tested | video | `FiltersForm` | video compares pixels, program | Yes | |
| Enable, order, limits and storage of filters | Tested | scenes | `FiltersForm` | scenes, program | Yes | |
| Hotkeys in Windows and in the program | Tested | hotkeys | `HotkeysPage` | hotkeys, app, program | Yes | |
| Conflicts and reserved keys | Tested | hotkeys | `HotkeysPage` | hotkeys, program | Yes | |

## Profiles and files

| Feature | Status | Backend | UI | Automated test | Manual verification | Limitations |
|---|---|---|---|---|---|---|
| Profiles, scene collections | Tested | project, app | Top bar | app, program `settings` | Yes | |
| Import and export | Tested | project | File menu | app, program `files` | | |
| Versions, atomic writes, backups, damaged files | Tested | project | Notices | project | | |
| Taking over the data of Rift Studio | Tested | project, app, streaming | Notices | app: settings, scenes, two stream keys, second start, a key that cannot be copied | Data and test keys that version 0.2.0 has made | The sizes of the panels start again |
| List of recordings, open, show in folder | Tested | project, app | `Recordings` | app, program | Yes | Opening a player only by hand |

## Plugins and diagnostics

| Feature | Status | Backend | UI | Automated test | Manual verification | Limitations |
|---|---|---|---|---|---|---|
| WebAssembly plugins with permissions and limits | Tested | plugins | `PluginsPage` | plugins, app, program `files` | Yes | Audio filters only |
| A broken plugin does not disturb a recording | Tested | plugins | `PluginsPage` | plugins | | |
| Example plugin | Tested | `examples/` | | plugins, program | Yes | |
| Log with filter and export | Tested | diagnostics | `Diagnostics` | diagnostics, program | Yes | |
| Report without keys and user name | Tested | app | `Diagnostics` | app, program | Yes | |
| Counters for processor, memory, graphics, frames, queues, sound gaps | Tested | diagnostics, engine | `Diagnostics` | diagnostics, app | Yes | |

## Release

| Feature | Status | Backend | UI | Automated test | Manual verification | Limitations |
|---|---|---|---|---|---|---|
| Check script | Tested | `scripts/check.ps1` | | Deliberate errors are found | Yes | |
| Installer | Tested | `scripts/package.ps1` | | `scripts/check-package.ps1`: all program tests with the installed copy | Update during a recording, removal with data and keys | Not signed. Its pages were gone through once, in Russian and over an existing installation |
| Portable package | Tested | `scripts/package.ps1` | | `scripts/check-package.ps1`: same files as installed | All program tests, own data folder | Not signed |
