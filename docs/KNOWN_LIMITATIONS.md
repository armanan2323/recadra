# Known limitations

Status of version 0.1.0. Everything here is known and explained in the program where it
matters.

## Not included

- **Browser source.** Showing web pages inside a scene needs a second web view that is
  captured without a window. This was not built for version 0.1.0, and the program does not
  offer it. If a scene file contains such a source, it shows a message instead.
- **OBS plugins.** They are native programs and are not supported.
- **AMD encoders.** Rift Studio looks for them and tests them, but no AMD graphics card was
  available. They count as untested.
- **NDI, virtual camera, replay buffer, studio mode, several streams at once, remote control.**
  They were not part of the plan for this version.

## Not tested, because the devices were missing

- More than one display, displays with different scaling at the same time, and HDR displays
- Computers with other graphics cards than a notebook with Intel and NVIDIA
- Capture cards, cameras other than one 720p webcam, and surround sound devices
- Computers with ARM processors, Windows 10, and computers without WebView2
- Streams to public services with the current version. All automated tests use a local server.

## Capture

- **Desktop Duplication** fails when Windows assigns a display to the other graphics card of a
  notebook. "Automatic" uses Windows Graphics Capture first and is not affected.
- **Games in exclusive fullscreen** may not be found, because Rift Studio puts no code into
  games. Borderless and windowed fullscreen work.
- **Minimized windows** deliver no new pictures. Protected content stays black.
- HDR content is captured with the standard range of colors.

## Encoding

- The included FFmpeg contains no x264 and no x265, because their license (GPL) does not allow
  that in a program under other terms. Software encoding uses OpenH264, the encoder of Windows
  and SVT-AV1. At the same bit rate, x264 looks better than the first two.
- **HEVC has no software encoder.** Without a suitable graphics card, Rift Studio uses H.264.
- **AV1 in software** reaches about 46 frames per second at 1080p on the development computer,
  too slow for 60. AV1 on graphics cards needs newer models than the one tested here.
- OpenH264 and the Windows encoder have no speed presets. The Windows encoder follows the bit
  rate only loosely. OpenH264 adds keyframes when the picture changes suddenly.
- Frames travel from the graphics card through the main memory to the encoder, also when both
  use the same card. That costs some performance.
- Recording and stream are encoded separately, even with the same settings.
- Recording is never free. How much it costs depends on the size, the frame rate and the
  encoder. [CAPABILITIES.md](CAPABILITIES.md) has measurements.
- **A game that fills the graphics card on which Rift Studio works** makes the recording
  stutter, because the recording has no priority. That happens on computers with one graphics
  card if the game has no frame limit. On notebooks with two cards, "Automatic" uses the one
  that drives the display, and the game usually runs on the other.

## Files

- A crash or power failure costs the last one or two seconds. Until it is repaired, the
  file shows no length in some players.
- MOV files can contain AAC and PCM sound, MP4 files AAC, Opus and FLAC. MKV takes all.
- A repeated video whose length is not a multiple of the frame time can be off by half a frame
  after the first repetition.

## Sound

- Noise suppression (RNNoise) is made for speech and steady noise. A fan disappears within one
  or two seconds. Loud white noise stays. It is not a studio tool.
- Monitoring is about 25 ms late, which is normal for shared Windows playback.
- With surround sound, noise suppression treats every channel separately.

## Streaming

- Only RTMP and RTMPS. No SRT, WebRTC or HLS.
- HEVC and AV1 use the newer "enhanced RTMP". AV1 was tested with a local server, HEVC was not.
  Not every service accepts them. H.264 always works.
- On Windows, a server that refuses the connection is noticed after about two seconds.
- When the connection is too slow, pictures are dropped. The bit rate is not lowered by itself.

## Program

- The interface is available in English only.
- The installer and the program are not signed, so Windows warns before the first start.
- There are no automatic updates.
- With several copies of the portable version, stream keys belong to the Windows user and are
  not copied to another computer.
- While other programs change passwords in the Windows Credential Manager at the same moment,
  Windows sometimes loses a change. Rift Studio checks and repeats it.
- Plugins can only be audio filters. They run in an interpreter, which limits how much they can
  compute. There is no catalog of plugins.
