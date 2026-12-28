# User guide

## Installing

Download one of the two packages from the
[latest release](https://github.com/armanan2323/recadra/releases/latest).

**Installer.** Start `Recadra-<version>-setup.exe`. It installs for your Windows user and
needs no administrator rights. Windows may warn about an unknown publisher, because the file
is not signed. Choose "More info" and "Run anyway" if you trust where you got it.

**Portable.** Unpack `Recadra-<version>-portable.zip` and start `recadra.exe`.
Settings, scenes and logs stay in the folder `portable-data` next to it.

Recadra needs Windows 11 (64 bit) and the WebView2 runtime, which is part of Windows 11.

## Updating

Start the installer of the new version. It finds the older one and asks what to do with it. Choose
"Do not uninstall", and the new version takes its place. Settings, scenes, the list of recordings
and stream keys stay. They also stay with "Uninstall before installing", as long as you do not tick
"Delete the application data" in the window that follows.

For the portable version, copy the folder `portable-data` next to the new `recadra.exe`.

## Coming from Rift Studio

Up to version 0.2.0 the name of the program was Rift Studio. At its first start, Recadra copies
settings, scenes, plugins and stream keys from there. Check that everything has arrived, and then
uninstall Rift Studio in the Windows settings. If you choose "Delete the application data" there,
only what Rift Studio has stored is deleted, not the copy.

For the portable version, copy the folder `portable-data` next to `recadra.exe`.

## The first start

Recadra starts in Russian if Windows lists Russian before English, and in English otherwise. You can
choose the other one at the top of the setup assistant, and later in Settings > General. This guide
uses the English names.

The setup assistant asks which display, sound and microphone to use and where recordings go.
Nothing is captured before you finish it. "Start with an empty scene" skips all of this. You
can open the assistant again with Help > Setup assistant.

## The window

| Place | Content |
|---|---|
| Top | Menus, profile, scene collection, and whether you record, stream or keep a replay |
| Left | Scenes, and the sources of the selected scene |
| Middle | Preview. What you see here is recorded and streamed. |
| Right | Record, Go live and Replay, and the tabs Session and Source |
| Bottom | Audio mixer, and a line with frame rate, dropped frames, load and free disk space |

Drag the lines between the panels to change their sizes. View > Reset panel sizes undoes
that. View also has the light theme.

## Scenes and sources

A scene is an arrangement of sources. Only the selected scene is recorded and streamed.

Add a source with the plus button above the source list, with File > Add source, or by
dropping pictures and videos onto the window. Sources at the top of the list lie in front.

| Source | Notes |
|---|---|
| Display | One monitor. While you capture a display, the window of Recadra is left out of the picture. You can change that in Settings > General. |
| Window | Works while other windows cover it. A minimized window delivers no new pictures. |
| Game | The program that fills the screen, or one that you choose. See [Games](#games). |
| Camera | Webcams and capture cards. The camera is only on while the source is visible. |
| Image, media file | Recadra tells you if the file is missing. "Change" chooses its new place. |
| Browser | A web page, for example an overlay with alerts or chat. See [Web pages](#web-pages). |
| Text, color | For titles and backgrounds |
| Microphone, desktop audio | Sound without a picture |

In the preview:

- Drag a source to move it. It snaps to edges and centers. Hold Ctrl to prevent that.
- Pull the handles to resize it. Hold Shift to change the proportions, or Alt to crop.
- The arrow keys move it by one pixel, with Shift by ten.
- The right mouse button opens a menu with fit, fill, flip, order and more.

The Source tab on the right has all settings, exact numbers for the position, and filters.
Changes to scenes and sources can be undone with Ctrl+Z, up to 100 steps back.

A source can appear in several scenes. "Show a second time" uses the same source again, so
changing its settings changes it everywhere. "Duplicate" creates an independent copy.

## Web pages

A browser source shows a web page inside of the scene. Services for alerts, chat or goals
give you the address of such a page and usually call it overlay or widget. Copy it into the
field "Address". Treat it like a password, because it often contains a key.

- **Page size** is the size of the window that the page believes to be in. New pages get the
  size of the canvas, which fits most overlays.
- **Styles (CSS)** change the look of the page. The first ones hide its background, so that
  the scene is visible behind it. Delete them to see the page as it is.
- **Load again when shown** closes the page while its source is hidden, and starts it from the
  beginning when it is shown. Otherwise the page stays open and goes on.
- **Load page again** below the settings helps when a page is stuck.

Pages have no sound in Recadra and cannot be clicked. If a page cannot be loaded, the Source
tab says why, and Recadra tries it again by itself.

## Sound

Every source with sound has a strip in the mixer with volume, mute and level. The mark at the
top of the level turns red for a moment when the sound is too loud. Lower the volume then.

- **Filters**: noise suppression, noise gate, compressor, expander, limiter, high-pass, gain
  and plugins. They work from top to bottom. Noise suppression removes steady sounds such as
  fans. It cannot restore a bad recording.
- **Tracks**: a recording can have up to six tracks, for example to keep your voice apart
  from the game. Choose the recorded tracks in Settings > Recording and the tracks of a source
  in its sound settings.
- **Monitoring**: the headphone button plays a source for you. Choose the playback device in
  Settings > Audio. Recadra does not play sources that record the same device, because that
  would cause an echo.
- **Sync offset**: moves the sound of a source from 0.5 seconds earlier to 2 seconds later.

## Recording

Press Record. The frame around the preview and the text at the top turn red while recording.
You can pause, and the pause is cut out of the file.

- **MKV** is the default. It works with every kind of sound.
- **MP4 and MOV** are completed every second while recording, so that they survive a crash.
- "Also create an MP4 file afterwards" copies the MKV without encoding it again. You can do
  the same later from the menu of a recording.

If the computer fails while recording, Recadra finds the file at the next start and
offers to repair it. Usually only the last one or two seconds are missing.

Recadra warns when the disk is nearly full, and it completes the file before there is no
space left. The limits are in Settings > Recording.

## Replay

The replay keeps the last seconds in memory, so that you can save something after it has
happened.

1. Switch on "Replay" below the Record button. The top of the window now says "Replay on".
2. Press "Set a key", choose keys for "Save the replay" and save the settings. You need the keys
   during a game.
3. Press the keys when something was worth keeping. Three rising notes tell you that the video is
   in the folder of your recordings. Its name begins with "Replay".

The replay goes on afterwards, and you can record and stream at the same time.

- **Length**: 30 seconds. Settings > Recording allows 5 to 300. A video often gets up to two
  seconds longer, because it has to begin with a complete picture. The button shows how much
  there is so far.
- **Quality**: size, encoder, quality and sound tracks are those of your recordings. If you change
  them, switch the replay off and on again.
- **Load**: the replay encodes all the time. For a game, that is the same as a recording. If you
  record as well, everything is encoded twice.
- **Memory**: about as much as a recording of that length needs on the disk, but never more than
  1 GB. If that is not enough for the length that you have chosen, the replay is shorter. The
  Session tab shows how much is in use. The encoder can need about 300 MB more.
- **Off**: the replay never starts on its own, also not with Recadra. When you switch it off or
  close Recadra, everything that you have not saved is gone.

Two rising notes mean that the replay is on, two falling ones that it is off, and two low ones
that something went wrong. Recadra then shows a message. If you record the sound of the computer,
these notes are part of it. Settings > General switches them off.

## Clips

A clip is a part of a recording as a file of its own. The recording does not change.

1. Open File > Recordings and press the scissors next to a recording. The menu of a recording in
   the Session tab has "Create a clip" as well.
2. Play the recording and press "Start here" and "End here", or drag both ends in the strip of
   pictures. The mouse wheel shows more or less of the recording, and with Shift it moves the
   strip. The arrow keys move an end by 0.1 seconds, together with Shift by one second.
3. Press "Create clip". The file is saved next to the recording and appears in the list.

- **As recorded** keeps the shape of the picture.
- **Vertical** is made for phones: 1080 x 1920, as TikTok, YouTube Shorts and similar services
  want it. "Cut out a part" fills the whole height, and you drag the frame to what matters. It
  stays there during the clip. "Show all" puts the whole picture in front of a blurred copy.
- **Sound**: a clip gets the track that you choose, or none.
- **Copy without encoding again** takes a moment and keeps the quality and all tracks. The clip can
  then begin a few seconds before the start that you have chosen.

Recadra does not upload clips. YouTube treats square and vertical videos of up to three minutes as
Shorts.

## Streaming

1. Open Settings > Streaming and choose your service. Recadra knows the addresses of YouTube and
   Twitch.
2. Press "Get key". Your browser opens the page of the service that shows your stream key. Sign in
   there if necessary, and copy the key. If Recadra already has a key, press "Replace" first.
3. Paste the key into Recadra. Keep it to yourself: whoever has it can stream on your channel.
4. Press "Save and close", which also saves the key, and then "Go live".

Services want something from you before the first stream:

- **YouTube** wants a [verified channel](https://support.google.com/youtube/answer/2474026), and it
  can take up to 24 hours before it allows the first stream. Do this the day before.
- **Twitch** wants
  [two-factor authentication](https://safety.twitch.tv/s/article/Two-Factor-Authentication) for your
  account.

For every other service, choose "Other" and enter the address that it shows in its settings. It looks
like `rtmps://live.example.com/app`. Prefer `rtmps`, which is encrypted. You can also enter another
server of Twitch from its [list](https://help.twitch.tv/s/twitch-ingest-recommendation) there. The
addresses in this list end with `/{stream_key}`. Recadra leaves that out, because the key has a field
of its own.

The Session tab shows the connection, bit rate and dropped frames. If the connection breaks,
Recadra connects again after 2, 4, 8 and more seconds. "Connect now" does not wait.

If frames are dropped, your connection is slower than the bit rate. Lower the bit rate in
Settings > Streaming. It should be clearly below your upload speed.

You can record and stream at the same time, with separate sizes, encoders and bit rates.

### Two services at the same time

Settings > Streaming > "Second server" sends the stream to another service as well, for example to
Twitch and YouTube. You choose the service and save a stream key there in the same way.

- **Upload**: each service gets a copy of its own, so your connection has to send twice as much.
  With 6000 kbit/s for the picture, that is 12.3 Mbit/s all the time. The settings show the number
  for your bit rate. For the computer it is hardly more work than one stream.
- **Start**: the stream begins when both services have accepted it. If one refuses, neither gets a
  picture, and the message says which one it was.
- **Interruptions**: if one connection breaks, the other goes on. The top of the window then says
  "Live on 1 of 2". When Recadra has given up a service, a message tells you, and "Connect now" in
  the Session tab tries it once more.
- **Rules**: look at the terms of your services first. Twitch allows other streams at the same
  time, but the one on Twitch must not be worse, it must not lead viewers to the other one, and it
  must not show the chats of several services together. That was the state in December 2026. The
  [guidelines of Twitch](https://help.twitch.tv/s/article/simulcasting-guidelines) have the details.

## Games

"Game" finds the program that fills a monitor and captures its window. Recadra puts
nothing into other programs, so it does not disturb protection against cheating. Set the
game to "borderless" or "windowed fullscreen". Some games in exclusive fullscreen can only be
captured as a display.

The recording needs some time of a graphics card. If your notebook has two, leave the graphics
card and the encoder in the settings on "Automatic": Recadra then works on the card that
drives the display, and the game can have the fast one for itself. With one graphics card,
limit the frame rate of the game to a value that it always reaches. Otherwise it leaves nothing
for the recording, which then stutters.

## Hotkeys

Settings > Hotkeys assigns keys to recording, the replay, streaming, muting, scenes and
screenshots. A hotkey works everywhere in Windows or only while Recadra is in front. Recadra says if
a combination is used twice, taken by another program or reserved by Windows.

Help > Keyboard shortcuts (F1) lists the fixed keys.

## Profiles and scene collections

A **profile** contains the settings for picture, sound, recording and streaming. A **scene
collection** contains scenes and sources. You switch both at the top, for example between
"Lessons" and "Games". The Export entries in the File menu write them to a file for another
computer. Stream keys are never exported.

## Plugins

Settings > Plugins installs audio filters of other authors. They run in a sandbox without
access to your files and the network. [PLUGINS.md](PLUGINS.md) describes how to write one.

## Where things are

| | Installed | Portable |
|---|---|---|
| Settings, scenes, plugins | `%APPDATA%\dev.recadra.desktop` | `portable-data\config` |
| Logs and caches | `%LOCALAPPDATA%\dev.recadra.desktop` | `portable-data\local` |
| Recordings | Your Videos folder, or the folder in Settings > Recording | the same |
| Stream keys | Windows Credential Manager | the same |

## Removing it

Uninstall Recadra in the Windows settings. "Delete the application data" also removes
settings, scenes, logs and stream keys. Recordings are never deleted. For the portable
version, delete the stream key in Settings > Streaming and then the folder.
