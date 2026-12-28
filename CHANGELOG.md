# Changes

## 0.6.0 (2026-12-28)

- **Choose your streaming service.** Settings > Streaming knows the addresses of YouTube and Twitch, so
  you no longer have to look them up. "Get key" opens the page with your stream key in the browser, and
  a hint says what the service wants before the first stream. If you change the service later, Recadra
  reminds you that it needs a key of its own. For other services you enter the address as before.
- **Fixed:** Twitch lists its servers with `/{stream_key}` at the end. Recadra accepted such an address,
  but no stream could work with it. This part is now left out.
- **Fixed:** A new stream key got lost without a word if you pressed "Save and close" instead of
  "Save key". Now both save it, and Recadra asks before a new key is thrown away.

## 0.5.1 (2026-12-27)

- **Fixed:** When the computer was too slow for the chosen frame rate, parts of the sound were missing
  in recordings and streams. Sound now comes before pictures.
- **Fixed:** In the same situation, a recording with an Intel encoder could take several gigabytes of
  memory.
- **Fewer lost pictures on a busy computer.** A picture that is not drawn in time is replaced by a copy
  of the last one. These copies no longer take the place of new pictures when the encoder is behind.
  After a short interruption, files keep their constant frame rate.

## 0.5.0 (2026-12-27)

- **Russian interface.** All windows, menus, settings, hints and messages are available in Russian.
  Recadra starts with it if Windows lists Russian before English. Otherwise you choose it at the top of
  the setup assistant or in Settings > General. The change takes effect at once, also during a
  recording. The installer speaks Russian as well.
- **Fixed:** In the list of recordings, the button with the three dots was on a line of its own.
- **Fixed:** In Settings > Advanced, the path of a folder with a long name did not fit into the window.
- **Fixed:** A window could take the keyboard a moment after it had appeared, so that the first
  letters went to the wrong place.

## 0.4.0 (2026-12-26)

- **Replay.** Recadra can keep the last seconds in memory. When something was worth keeping, a key
  or a button saves them as a video, also during a game. The replay is off until you switch it on,
  and nothing is written to the disk before you save it.
- **Clips.** "Create a clip" cuts a part out of a recording, as it was recorded or as a vertical
  video for TikTok, YouTube Shorts and similar services. For a phone you choose which part of the
  picture is shown, or you show all of it in front of a blurred copy. The recording stays as it is.
- **Two streaming services at the same time.** A stream can also go to a second server, with a
  stream key of its own. If one connection breaks, the other goes on. Your internet connection has
  to send everything twice.
- **Sounds for keys.** During a game you hear whether the replay was switched on, saved or
  switched off, or whether something went wrong. The same is possible for recordings and streams,
  where it is off at first because the sound would be part of them. Settings > General has both.
- **Fixed:** File > Exit asks first while a new file is being created, as the close button of the
  window already did. Until now, a conversion that was still running was lost.
- **Fixed:** If the computer was very busy at the end of a recording, the list could show a length
  that was a little too short.

## 0.3.0 (2026-12-26)

**Rift Studio is now called Recadra.** The old name also belongs to a music program for Windows.

- At its first start, Recadra copies settings, scenes, plugins and stream keys from Rift Studio. What
  Rift Studio has stored stays until you uninstall it. Only the sizes of the panels start again.
- Exported profiles and scenes of Rift Studio can be imported.
- Plugins need version 2 of the interface, because its functions carried the old name.
  [docs/PLUGINS.md](docs/PLUGINS.md) says what to change.

## 0.2.0 (2026-12-24)

The first public version, still called Rift Studio.

- **Web pages as sources.** Overlays, alerts and chat from the internet can be part of a scene.
- **Less effect on games on notebooks with two graphics cards.** Rift Studio now works on the
  card that drives the display and prefers the encoder of that card. The game can have the
  fast card for itself.
- **Recordings with Intel Quick Sync start at once.** They used to start more than a second
  after the click.
- Closing the window during a recording completes the file. It is no longer listed as
  interrupted.
- The top of the window shows when a recording is starting or being saved.
- The packages contain the licenses of all libraries inside FFmpeg. Rift Studio itself is
  under the MIT License.

## 0.1.0 (2026-12-24)

Not published.

- Scenes with displays, windows, games, cameras, pictures, videos, text and colors
- Audio mixer with filters, monitoring and up to six tracks
- Recording to MKV, MP4 and MOV, and repair of interrupted files
- Encoders of NVIDIA and Intel graphics cards, and software encoders
- Streaming over RTMP and RTMPS with automatic reconnection
- Transitions, hotkeys, profiles, scene collections and sandboxed audio plugins
