# Security, privacy and network

## What Rift Studio captures

Nothing before you add a source or finish the setup assistant. A source captures only while
it is visible in the current scene, or while it is one of the sounds for all scenes. Cameras
and microphones are released when their source is hidden or removed. Recording and streaming
are shown at the top of the window, by the red frame around the preview and by the buttons.

No picture and no sound leaves the computer unless you stream.

## Network

| Connection | When | What is sent |
|---|---|---|
| The streaming server that you entered, RTMP or RTMPS | While you stream | Picture, sound and stream key |
| Microsoft, `go.microsoft.com` | Only the installer, and only if the WebView2 runtime is missing | A download request |

Rift Studio has no telemetry, no crash upload, no accounts and no update check. The user
interface is part of the program, and its content security policy allows no other addresses.
WebView2 is a part of Windows and follows the privacy settings of Windows and Edge.

Plain RTMP is not encrypted. Everybody on the way can read the stream key. Use an address
that starts with `rtmps` if your service has one. Certificates are checked, and there is no
way to switch that off.

## Stream keys

- Keys are kept in the Windows Credential Manager, as `Rift Studio/stream-key/<profile>`. Windows
  encrypts them for your user account.
- They are not in settings, profiles, exports, logs or reports. An automated test searches
  the whole data folder for the key.
- The user interface can store and delete a key but never read it.
- Addresses with a user name, password or parameters are refused, because the address is part
  of the profile. A parameter belongs to the key.
- Deleting a profile deletes its key. The uninstaller does the same if you let it delete the
  application data.

Other programs that run under your Windows account can read the Credential Manager. That
holds for all Windows programs that use it.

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
- Names from imported files cannot point outside of the data folder.
- Media files are decoded by FFmpeg inside of the program. Playlists that point to the network
  are refused. Open only files from sources that you trust, and keep Rift Studio up to date.
- Plugins run in a WebAssembly interpreter without access to anything but the sound of their
  source. See [PLUGINS.md](PLUGINS.md).
- FFmpeg is loaded from the program folder. If you choose another folder or allow the `PATH`,
  the libraries there run with all rights of the program.
- Rift Studio needs no administrator rights and changes no settings of Windows.

## Reporting a problem

There is no public address for security reports yet. The owner of the project should add one
here before the first release.
