# Implementation plan

The work packages of the first versions, with their risks and the check that has to
pass before each one counts as finished. Current progress is in `FEATURE_MATRIX.md`.

## Structure

```text
ui/               React + TypeScript. Holds view state only.
  |  typed commands and events (Tauri IPC)
src-tauri/        Application shell: window, dialogs, one instance, packaging
  |
recadra-app       The application without its window: state, commands, events, undo
  |
recadra-engine    The running session: graphics thread, sources, recorder, transitions
  |
  +-- recadra-video        Direct3D 11 compositor, filters, transitions, preview
  +-- recadra-capture      Display, window, game and camera capture
  +-- recadra-audio        WASAPI capture, mixer, DSP, meters, monitoring
  +-- recadra-encoding     Encoder detection, encoder threads, recording files
  +-- recadra-streaming    RTMP output, reconnect, stream key storage
  +-- recadra-devices      Enumeration and change notifications
  +-- recadra-hotkeys      Global shortcuts
  +-- recadra-plugins      WebAssembly sandbox
  +-- recadra-project      Settings, profiles, scene files, recordings list
  +-- recadra-diagnostics  Logs, counters, reports
  |
  +-- recadra-scenes       Scene model (plain data, no I/O)
  +-- recadra-ffmpeg       Safe wrapper around the FFmpeg libraries
  +-- recadra-core         Errors, clock, geometry, ids
```

## Milestones

| | Work | Main risk | Done when |
|---|---|---|---|
| M0 | Audit, workspace, FFmpeg wrapper, project files, logging, checks | FFmpeg licence and ABI | `scripts/check.ps1` passes |
| M1 | Enumeration, display/window/camera capture, preview | GPU picture inside a web based UI | A real display appears in the preview; capture tests pass |
| M2 | Compositor, all visual source types, transforms, persistence | Rust and TypeScript transforms drifting apart | Rendered pixels match expected values; shared test vectors pass |
| M3 | WASAPI capture, mixer, filters, meters, monitoring | Clock drift between devices | Mixer tests with synthetic signals pass; real devices show levels |
| M4 | Encoder threads, muxing, pause, recovery, library, remux | A/V sync; crash safety | Recorded files are probed and decoded by tests; sync error below one frame |
| M5 | Encoder detection with real test encodes, settings mapping | Vendor specific option names | Every encoder shown as available has produced decodable output |
| M6 | RTMP/RTMPS, credential storage, reconnect, metrics | Blocking network calls | Stream received by a local RTMP server; reconnect test passes |
| M7 | Transitions, hotkeys, profiles, import/export, diagnostics | Leaking secrets into reports | Workflow tests in the real application pass |
| M8 | Plugin sandbox, example plugin | A plugin blocking audio | A misbehaving plugin is stopped while audio continues |
| M9 | Release build, installer, portable package, user docs | Missing DLLs in the package | The packaged application records a file |

## Dependencies between milestones

M1 and M3 are independent. M2 needs M1. M4 needs M2 and M3. M5 extends M4. M6
needs M5. M7 and M8 build on a working session. M9 needs everything.

## Test approach

- **Unit tests** for arithmetic, validation, file formats, DSP and state machines.
- **GPU tests** render on a real or software (WARP) device and compare pixels.
- **Media tests** encode, write, probe and decode real files.
- **Page tests** open pages of a local server in WebView2 and compare pixels. No window
  appears.
- **Hardware tests** use the actual monitor, camera or microphone. They are marked
  `#[ignore]` with the reason "hardware" and run through `scripts/check.ps1 -Hardware`.
- **Application tests** drive the real program through the WebView2 debugging
  port, with its data in a temporary folder.

## State on 2026-12-24

The milestones are finished. The browser source of M2 came last. `FEATURE_MATRIX.md` shows what
was tested and how.

Next steps, the most important first:

1. Stream to a public service, which needs an account.
2. Test with several monitors, an HDR display, an AMD graphics card and real games.
3. Sign the packages.
4. Sound of web pages in the mixer.
5. Pass pictures to an encoder on the same graphics card without copying them.
