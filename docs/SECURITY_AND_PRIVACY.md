# Security, privacy and network

## What Recadra captures

Nothing before you add a source or finish the setup assistant. A source captures only while
it is visible in the current scene, or while it is one of the sounds for all scenes. Cameras
and microphones are released when their source is hidden or removed. Recording and streaming
are shown at the top of the window, by the red frame around the preview and by the buttons.

The replay keeps picture and sound of the last seconds in memory, but only after you have
switched it on. It is off after every start of Recadra. The top of the window and a blue dot on
the button in the taskbar show that it is on. Only saving writes a file. Everything else is
forgotten when newer seconds take its place, when you switch the replay off and when Recadra
ends. Like all memory of programs, Windows can write it to its page file in the meantime.

A web page is opened when its source is shown for the first time. It then stays open while it
is hidden, until the source is removed, another scene collection is chosen or the program
ends. "Load again when shown" closes it instead.

No picture and no sound leaves the computer unless you stream.

## Network

| Connection | When | What is sent |
|---|---|---|
| The streaming server that you entered, RTMP or RTMPS, and the second one if you have switched it on | While you stream | Picture, sound and the stream key for this server |
| The addresses of your browser sources, and everything that these pages load | While the page is open | The same as from every browser: your network address and cookies of earlier visits |
| The page of YouTube or Twitch with your stream key, in your own browser | When you press "Get key" | Nothing from Recadra. Your browser opens `www.youtube.com/live_dashboard` or `dashboard.twitch.tv/settings/stream` |
| Microsoft, `go.microsoft.com` | Only the installer, and only if the WebView2 runtime is missing | A download request |

Recadra has no telemetry, no crash upload, no accounts and no update check. The user
interface is part of the program, and its content security policy allows no other addresses.
To cut clips, it asks the program for pieces of a recording at `recording.localhost`. That is no
network connection. It names an entry in the list of recordings and never a path, so it cannot
reach other files.
WebView2 is a part of Windows and follows the privacy settings of Windows and Edge. In browser
sources, its check of addresses by Microsoft (SmartScreen) is off, because addresses of overlays
can contain keys.

Plain RTMP is not encrypted. Everybody on the way can read the stream key. Use an address
that starts with `rtmps` if your service has one. Certificates are checked, and there is no
way to switch that off.

## Stream keys

- Keys are kept in the Windows Credential Manager, as `Recadra/stream-key/<profile>`, and the one
  for the second server as `Recadra/stream-key/<profile>/second`. Windows encrypts them for your
  user account.
- Up to version 0.2.0 they were called `Rift Studio/stream-key/<profile>`. Recadra copies them once,
  at the first start with such a profile. The old entries belong to Rift Studio. Its uninstaller
  deletes them if you let it delete the application data.
- They are not in settings, profiles, exports, logs or reports. An automated test searches
  the whole data folder for the key.
- The user interface can store and delete a key but never read it.
- Addresses with a user name, password or parameters are refused, because the address is part
  of the profile. A parameter belongs to the key.
- Deleting a profile deletes its keys. The uninstaller does the same if you let it delete the
  application data.

Other programs that run under your Windows account can read the Credential Manager. That
holds for all Windows programs that use it.

## Web pages in scenes

Pages come from strangers. They run in the sandbox of WebView2 and can do what a page in every
browser can do without asking: draw, run scripts and use the network. In addition:

- They have a browser process and a data folder of their own (`browser`, next to the logs), apart
  from the user interface. They cannot reach the commands of Recadra.
- Camera, microphone, screen, location, notifications and reading the clipboard are refused
  without a question. So are downloads, new windows, printing, dialogs, other programs, sign-in
  windows and servers with a certificate that is not valid.
- Only `http` and `https` addresses are opened. Files could show what is on your computer.
- Passwords and forms are not saved.

A test opens a page that tries this, and looks for windows and files afterwards. Only a wrong
certificate was not tried.

The address of a page is part of the scene collection and of its exports. **Addresses of
overlays often contain a key**, so do not give such an export to others. The log only contains
the name of the server. A collection of somebody else can contain pages, too. They are
opened as soon as their scene is shown.

## Logs and reports

Logs stay on the computer. Stream keys and the parameters of addresses are replaced by
`[hidden]` before a line is stored, also in messages from FFmpeg and in crash reports. The
name of the user folder is replaced as well. The log can contain names of windows, devices,
scenes and files, so read it before you share it.

## How the parts are separated

- The interface runs in WebView2 without access to files, programs or the network. It sends
  typed commands to the program, which checks every value. No command runs a program or takes
  a command line.
- Files are chosen in the file windows of Windows, which belong to the program and not to the
  web page. "Open" works only for recordings in the list, and only for video files.
- "Get key" can open two web pages, and both addresses are part of the program. The interface only
  says which service it is.
- Web pages in scenes are apart from everything else, see [above](#web-pages-in-scenes).
- Names from imported files cannot point outside of the data folder.
- Media files are decoded by FFmpeg inside of the program. Playlists that point to the network
  are refused. Open only files from sources that you trust, and keep Recadra up to date.
- Plugins run in a WebAssembly interpreter without access to anything but the sound of their
  source. See [PLUGINS.md](PLUGINS.md).
- FFmpeg is loaded from the program folder. If you choose another folder or allow the `PATH`,
  the libraries there run with all rights of the program.
- Recadra needs no administrator rights and changes no settings of Windows.

## Reporting a problem

Open an [issue](https://github.com/armanan2323/recadra/issues). Everybody can read it, so leave
out stream keys and addresses of overlays. If others could abuse the problem, only write which
part is affected, and ask for a private way to send the details.
