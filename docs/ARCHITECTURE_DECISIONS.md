# Architecture decisions

Each entry states the decision, why it was made, and what was rejected.

## ADR-001: Rust workspace, Tauri 2, React

Tauri 2.13 with WebView2 is the shell, React 19 with TypeScript and Vite the user
interface, and Zustand holds typed view state. The Rust side owns devices, timing,
encoding and files. The UI sends typed commands and renders snapshots. TypeScript
types are generated from the Rust types with `ts-rs`, so both sides cannot drift.

Tauri 3 exists only as a pre-release and was not used. TypeScript stays at 6.0
because `typescript-eslint` does not support 7 yet.

## ADR-002: Direct3D 11 compositor on one thread

A single thread owns the immediate context, renders each frame at the profile's
frame rate and hands results to encoders and the preview. Direct3D 11 is what
Windows Graphics Capture, Desktop Duplication, Media Foundation and the hardware
encoders share, and it runs on every Windows 11 machine, including the WARP
software device used in tests.

Rejected: Direct3D 12 (more code for no gain at this scale) and wgpu (sharing
capture textures needs its unsafe HAL layer).

The compositor runs on the adapter that drives the primary monitor, so captured
frames do not cross between GPUs. On the hybrid laptop used for development that is
the integrated GPU. The display configuration of Windows names this adapter. DXGI is
only asked if that fails, because on hybrid laptops the driver can make it report the
displays on the GPU that it prefers for the program. That is the GPU of the games, and
a game without a frame limit leaves neither the compositor nor NVENC enough time.

The automatic encoder belongs to the same adapter for the same reason. This is only an
order of preference: if an encoder fails or was too slow in its test, the next one is
used. `CAPABILITIES.md` has measurements with a program that fills the other GPU.

All encoders receive frames through system memory, about 190 MB/s
for 1080p60. That works with every combination of graphics cards. Passing textures
directly to an encoder on the same GPU would save this copy and can be added later.

## ADR-003: Preview behind a transparent web view

The preview must update at the full frame rate without passing frames through the
web view, and menus, dialogs and transform handles must still appear on top of it.

The main window is created without a redirection surface
(`WS_EX_NOREDIRECTIONBITMAP`). A DirectComposition visual with its own swap chain is
attached *behind* the child windows, and WebView2 uses a transparent background. The
UI leaves a hole where the preview belongs.

This was verified with an experiment before anything depended on it: an animated
layer was visible through the hole, an opaque menu covered it completely, and a
half-transparent overlay blended to exactly half of the color below.

Rejected: a child window above the web view (hides menus and handles), and copying
frames into a `<canvas>` (costs CPU time and adds latency).

## ADR-004: FFmpeg libraries, LGPL build, loaded at run time

FFmpeg provides encoding, muxing, decoding and RTMP. Recadra uses a pinned
**LGPL** shared build (FFmpeg 9.1, from the BtbN builds linked by ffmpeg.org). It is
verified by SHA-256 in `scripts/fetch-ffmpeg.ps1`. The DLLs are loaded at run time:

- the application starts without them and can explain what is missing,
- users can replace them, as the LGPL requires,
- building Recadra needs no FFmpeg development files.

Bindings are generated with bindgen for this major version and committed. A
different major version is refused at load time, because structure layouts differ.

GPL encoders such as x264 and x265 are not available in this build. Software
encoding uses the Microsoft H.264 encoder included in Windows, OpenH264 and
SVT-AV1. A user may point Recadra to their own FFmpeg build instead.

Rejected: running `ffmpeg.exe` as a child process (no access to per-packet timing,
fragile error handling, raw video through pipes).

## ADR-005: One clock

All timestamps are nanoseconds on the performance counter (QPC). Windows Graphics
Capture, WASAPI and Media Foundation stamp their data with the same counter.

- Video frame `n` belongs to `t0 + n / fps`. When the compositor is late, the
  previous picture is repeated, so files have a constant frame rate.
- The audio mixer produces 10 ms blocks on the same timeline and reads a little in
  the past, so that packets from all devices have arrived.
- Each capture device has its own oscillator. The difference to the system clock is
  measured continuously and removed by resampling.
- A recording or stream starts at a video frame. Audio before that instant is cut
  to the sample.

## ADR-006: Bounded queues everywhere

Every queue between threads has a fixed length and a defined reaction to being full:

| Queue | When full |
|---|---|
| Compositor to video encoder | The frame is skipped and counted |
| Mixer to audio encoder | Holds two seconds. A full queue means the output has failed |
| Encoder to file | The encoder waits, which fills the queue above |
| Encoder to network | Frames are dropped up to the next keyframe and counted |
| Preview | The queued picture is replaced |

One thread encodes picture and sound of an output, and sound always comes first. It takes hardly
any time, while pictures of an encoder that is too slow wait without end. Up to version 0.5.0 both
had the same chance. An encoder with fewer than about 100 pictures per second then got too little
sound: it was lost after two seconds, and the finished pictures waited for it in memory. Quick Sync
hands out several megabytes for every packet, so packets now move to a buffer of their own size
as soon as they come out of an encoder.

The same thread makes the copies for late frames, up to 240 in a row. They take no place in the
queue, which belongs to new pictures. When half of the queue is taken, the encoder is behind and
makes no copies, because each of them would cost a new picture. Players then show the last picture
for longer.

## ADR-007: Versioned JSON instead of a database

Settings, profiles, scene collections and the recordings list are small documents
that are read and written as a whole. Each file carries a format name and version,
is replaced atomically, and has up to ten backups. A database would only pay off for
large indexed data, which does not exist here.

## ADR-008: Encoders must prove themselves

An encoder is offered only after it has encoded a short test sequence at run time.
Results are cached per driver, adapter and FFmpeg version. Presence of a DLL or a
GPU vendor name is not taken as evidence.

## ADR-009: Game capture without injection

"Game capture" finds the program that fills a monitor and captures its window with
Windows Graphics Capture. No code is injected into other processes, which avoids
conflicts with anti-cheat systems. Exclusive fullscreen games that bypass the
desktop compositor can only be captured as a display.

## ADR-010: Stream keys in the Windows Credential Manager

Keys are stored per profile as generic credentials, protected by the user's Windows
account. They never appear in profile files or exports. The key is registered with
the log redactor as soon as it is read.

## ADR-011: Plugins as WebAssembly modules

Plugins run in the `wasmi` interpreter with limits for memory and executed
instructions. They see only the functions their manifest asks for and the user has
approved. A plugin that traps or exceeds its budget is switched off while the audio
passes through unchanged. Native DLL plugins, including OBS plugins, are not
supported.

## ADR-012: The application without its window

`recadra-app` contains the whole application as one type, `Studio`. It knows nothing about Tauri.
The window, dialogs and the credential store are given to it from outside. Tests use the
application through the same commands as the interface, without a web view.

`src-tauri` passes everything through one Tauri command. A table in `command.rs` defines all
commands with their Rust types and generates the TypeScript functions, so a new command
cannot be forgotten on one side. The list is also the list of everything that the web page can do.

Changes go to the interface as events. Each one carries a revision number and the complete new
state of one area, so an event that arrives before the first snapshot or twice does no harm.
Levels and counters are not events. The interface asks for them 25 and 4 times per second and
stops while it is hidden, so a busy window never builds up a backlog.

Rejected: one Tauri command per function (types on both sides by hand) and sending levels as
events (a backlog as soon as the interface is slower).

## ADR-013: State of the interface

The interface keeps a copy of the application state that only events may change, and a separate
store for things like the open window or the selection. A control that is being moved shows its
own value until the application has confirmed it, and the old one if it fails. Only the newest
value of a movement is sent.

Settings of the selected source are shown in a panel next to the preview instead of a window
in front of it, because their effect is visible in the preview.

## ADR-014: Files survive a crash

Recordings are written so that a part is complete every second: clusters in MKV, fragments in
MP4 and MOV. When an MP4 or MOV file is finished in the regular way, it gets a normal index
and plays everywhere. The list of recordings is written before the recording starts. An entry
that is still open at the next start shows that the program did not end properly.

A test ends the program by force during a recording, repairs the file and decodes it.

Rejected: a regular MP4 file (unusable without its index) and converting every recording
afterwards (needs twice the space).

## ADR-015: Times are numbered before the encoder

Encoders disagree about the order and the distance of time stamps. Intel Quick Sync, for example,
derives them from the frame rate and sends them in the wrong order when pictures are missing.
Every encoder therefore gets consecutive numbers, and the real times are put back
into the finished packets. This also works for encoders that are added later.

## ADR-016: Packages

One script builds an installer (NSIS, through Tauri) and a portable archive from the same program
file. The installer works for the current user without administrator rights. FFmpeg is only added
at this point, so a normal build does not depend on it. The data folders have the name of the
Tauri identifier. The uninstaller can therefore delete them on request, and calls the
program to remove the stream keys, which Windows keeps elsewhere.

Rejected: MSI (needs WiX, and no advantage for one user) and MSIX (needs a signature).

## ADR-017: Web pages without a window

A browser source is a WebView2 in composition mode. The page draws into a visual that belongs to
no window, and Windows Graphics Capture records this visual (`CreateFromVisual`). The picture
arrives on the graphics card with its transparency, also while the program is minimized, and
the compositor treats it like that of a captured window.

An experiment came first. Colors and transparency were exact to the bit, also without a graphics
card (WARP) and on an invisible desktop. A page that moves was captured 60 times per second.
A page that stands still causes no frames and almost no work.

- **One thread per page.** WebView2 needs a thread that handles window messages. The graphics
  thread only takes finished pictures and never waits. All pages share one browser process.
- **No half pages.** A page is shown when it is loaded, has the styles of the user and has drawn
  itself with them. Until then the picture before stays. To know when the drawing has arrived,
  the program asks the browser for a screenshot, which is only made after that, and throws it
  away. A fixed pause was too short on a busy computer. Pages that are still not complete after
  five seconds are shown with what is there.
- **New settings without a new page.** Size and styles change in place, so an overlay keeps its
  state. Another address gets a new web view, because a page that hangs would block it.
- **Failures.** Errors of the server and crashes of the page are explained at the source, and the
  page is loaded again after 2, 5, 15 and then 30 seconds. If the whole browser ends, the
  source is opened again.
- **The window of WebView2.** Even in this mode, WebView2 lays a window of its own over the place
  of its owner. It is transparent, but Windows still finds it at the position of the mouse. The
  owner is therefore a hidden window outside of all displays. A test looks for windows on the
  displays.
- **Pages are strangers.** They have a data folder and a browser process apart from the interface,
  and everything that would ask, open or save something is refused.
  [SECURITY_AND_PRIVACY.md](SECURITY_AND_PRIVACY.md) has the list. WebView2 has events for all
  of it except printing and signing in with Windows. A script that runs before the page
  removes these two in all frames.
- **Pages are silent.** Their sound would go to the speakers past the mixer. Capturing the sound
  of the browser process could bring it into the mixer. That was not tried.

Rejected: a copy of Chromium in the package, such as CEF (more than 100 MB, and every security
update would need a new version of Recadra), capturing a real browser window (visible, without
transparency, stops when it is minimized), screenshots through WebView2 (encoded as PNG, far
too slow), and local files as pages (they could load other files of the computer).

## ADR-018: Quick Sync is prepared before it is needed

FFmpeg looks for the driver of Intel and loads it whenever an encoder opens. A recording
therefore started more than a second after the click, with NVENC after a third of a second. Now
the connection to the driver (a hardware device of FFmpeg) is made while nothing is recorded or
sent, and the next encoder takes it. On an Iris Xe it then opens in 0.05 s for H.264 and in
0.23 s for H.265. If a prepared connection does not work any more, for example after an update of
the driver, the encoder opens as before. While it waits, the connection takes 43 MB of memory
and no processor time.

Every connection belongs to one encoder. Sharing one between all of them came first, but the
driver (32.0.101.6790) ended the whole program when the eleventh encoder for H.265 was opened. A
hardware test repeats this with more encoders.

Rejected: only keeping the driver loaded, because opening still took 1.5 s.

## ADR-019: From Rift Studio to Recadra

Up to version 0.2.0 the name was Rift Studio, which a music program for Windows has as well. The
name was also part of the data folder, the stream keys, the files and the interface of plugins.

- **Copy instead of move.** The old program may still be installed. A mark in the new folder shows
  that a copy was interrupted, and the next start repeats it. Data that Recadra has stored itself is
  never replaced.
- **Stream keys once per profile.** A profile that was saved under the old name is the sign that its
  key has to be copied. It is saved again right after that. A key that is deleted later therefore
  does not come back, and portable copies need no other way.
- **Files keep their versions.** Only the name in them has changed. Both names are read, the new
  one is written.
- **Plugins get a new version of their interface.** Its functions carried the old name, too. Only
  the example was known to use them, so there is no second set of names.

Rejected: keeping the old names inside, because they would have to be explained forever.

## ADR-020: The replay keeps encoded packets

The replay saves something that has already happened. The last seconds therefore have to be
somewhere all the time.

- **Encoded and in memory.** 30 seconds of pictures in full HD at 60 FPS need 5.6 GB. Encoded they
  need as much as a recording of that length. `ReplayBuffer` takes the packets of an encoder in the
  place of a file. Saving copies references to them and writes them with the same code as a
  recording, so nothing is encoded again, the output goes on, and all file formats work.
- **It begins with a keyframe.** Players cannot show anything before one. The buffer drops whole
  groups of pictures as long as the wanted length remains. The replay asks for a keyframe every two
  seconds, also if recordings have fewer, so it is never more than about two seconds too long.
- **It ends with the newest picture.** Pictures take longer to encode than sound, above all while a
  game fills the graphics card. Sound that is newer stays in the buffer. Otherwise the last picture
  would stand still while the sound goes on.
- **An encoder of its own.** A recording can pause, have other keyframes and end at any time. That
  costs a second encoder while both run. Sharing one would save it, but only as long as all settings
  are the same.
- **Packets are copied into buffers of their size.** Quick Sync puts every packet into a buffer of
  3 MB, whatever its size. 30 seconds would have needed 5.6 GB.
- **1 GB is the limit.** The worst picture is noise. In full HD at 60 FPS it took 32 MB per second
  with Quick Sync and the default quality, so the limit is just enough for 30 seconds of it. The
  memory of the program grew by as much, and by about 300 MB for the encoder. The interface shows
  how long the replay really is.
- **Only the user switches it on.** There is no setting for starting it together with Recadra,
  because then picture and sound would be captured without anybody noticing.

Keys work while a game covers the window, so their result has to be heard. The notes are
calculated and played with `PlaySound`. They go to the default device like the sound of every
program, so recordings of the computer's sound contain them. For recordings and streams they are
off at first for that reason.

Rejected: keeping pictures (memory), writing short files all the time and joining them (writes
on the disk without end, and files that remain after a crash), and pictures above the game (needs
code inside of the game or a window above it, which can cost it its direct way to the display).

## ADR-021: Clips are cut in the program and encoded again

A clip is what people show to others, mostly on phones. It should not need a second program.

- **Encoded again.** Only that lets a clip begin and end where the user wants it, and only that
  changes its shape. The best encoder of the computer does it. Copying the packets is offered as a
  quick alternative. It has to begin at a keyframe.
- **Always H.264 and AAC in MP4.** That plays practically everywhere. A choice of formats would only
  be another question.
- **In the background.** One thread encodes while others decode and scale the next pictures. On the
  development computer that made 69 to 105 vertical pictures per second out of a recording with 60.
  All of them have a low priority, because a game or a recording can run at the same time.
- **The window plays the file itself.** WebView2 gets it through a protocol of its own, `recording`,
  in pieces of up to 4 MB. The page names an entry in the list of recordings and never a path. The
  protocol of Tauri for files would have needed rights for folders.
- **Single pictures when WebView2 does not know the format.** FFmpeg decodes them, and the window
  gets a JPEG. So every recording can be cut, whatever it contains. A video element that knows the
  sound but not the picture reports no error. It then has a width of zero, which is checked.
- **One place after the other.** Dragging asks for many places. If WebView2 is interrupted while it
  reads the index at the end of a file, it goes on without one and reads everything up to each
  place, which took minutes in a long recording. So the window waits until a place is reached. In a
  recording of 40 minutes with 3.5 GB, every place is now shown in less than a second. The event
  about a place can come when the player is already on the way to the next one. It then says
  nothing about that one and is ignored.
- **Three decoders for the strip.** The window asks for up to twenty pictures at once. With a
  recording in 4K, decoding all of them together needed 3 GB for a moment. Now they take turns, with
  one thread each. That needs about 70 MB and is quicker as well.

Rejected: a frame that follows the action by itself, because it would have to recognize what
matters, and several parts in one clip, because that is a video editor.

## ADR-022: One stream for two servers

- **Encoded once.** Both servers get the same packets by reference. Different bit rates would need a
  second encoder, which a graphics card with a game on it often cannot spare.
- **A connection of its own for each.** `StreamSink` has a queue, a network thread and attempts to
  reconnect for every server. If one is slow or breaks, the other loses no pictures as long as the
  line is fast enough. A keyframe that one of them needs after a gap goes to both.
- **Both or none at the start.** Recadra connects to both at the same time and sends pictures only
  when both have accepted. Otherwise somebody could stream for hours and find out later that one
  service never got anything. When one refuses, the other attempt is cancelled at once.
- **Afterwards each on its own.** The stream ends by itself only when no server gets it any more.
  One that was given up is reported and waits until the user wants another attempt.
- **Two and not any number.** Every further copy needs the full bit rate of the line. The code keeps
  a list, so more would be a question of the settings.
- **Two keys.** The second one has a name of its own in the Credential Manager and the same
  protection. The interface can store and delete both, but never read them.

Rejected: sending one copy to a service that distributes it. It would save bandwidth, but it needs
an account there, and the keys would leave the computer.

## ADR-023: Two languages, and English in the code

- **The English text is the key.** `t("Stop recording")` looks it up in `ui/src/texts/russian.ts`. The
  code stays readable, English needs no file of its own, and a text without a translation is an error
  of the compiler. Where one English word has two meanings, `"Live|state"` tells them apart.
- **Rust speaks English.** Messages of the application are finished English sentences. They are
  translated where they are shown, with the patterns in `ui/src/texts/messages.json`. Logs and the
  diagnostics report therefore stay in English, and others can help with them. A message that is
  still on the screen changes with the language.
- **Rust uses the same list** for the little that Windows shows by itself: the title of the window,
  file dialogs, and the first names of scenes, profiles and tracks. These names exist before anybody
  can choose a language, so they follow it until the setup is finished. Afterwards they belong to the
  user and are never translated.
- **Nobody has to notice what is missing.** One test reads the Rust sources and compares every
  sentence with the list, in both directions. Another one opens all windows, tabs and menus in Russian
  and looks for English words. The tests of the program check that the longer words fit.

Rejected: a library for translations. Texts with values, plural forms and units need about a hundred
lines here, and a library would not check the messages from Rust.
