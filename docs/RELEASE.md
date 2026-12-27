# Releases

## Building the packages

```powershell
npm ci
```

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-ffmpeg.ps1
```

```powershell
powershell -ExecutionPolicy Bypass -File scripts/check.ps1
```

```powershell
powershell -ExecutionPolicy Bypass -File scripts/package.ps1
```

The results are in `target/package`:

| File | Content |
|---|---|
| `Recadra-<version>-setup.exe` | Installer for the current Windows user (NSIS) |
| `Recadra-<version>-portable.zip` | The same program with `portable.txt`, which keeps all data in its folder |
| `SHA256SUMS.txt` | Checksums of both |

`package.ps1` stops if the program contains names of folders on this computer, if it needs the
Visual C++ runtime, if a component has an unknown license, or if FFmpeg was built with GPL
parts. The first build takes several minutes. The build needs the internet once for the NSIS
tools, which the Tauri CLI downloads into `target/.tauri`.

## Testing the packages

```powershell
powershell -ExecutionPolicy Bypass -File scripts/check-package.ps1
```

This compares both packages, installs the program into a temporary folder, runs all tests of
the program with the installed copy and uninstalls it again. It stops if Recadra is
installed for this user, because the test would replace that copy.

Also try these by hand before a release, because they need the desktop or the internet:

- Start the installer with a double click and go through its pages.
- Stream to the service that you want to support.
- Install on a computer without the development tools.

## Installer

- It installs to `%LOCALAPPDATA%\Recadra` without administrator rights. `/S` installs
  without questions, `/D=C:\folder` (last, without quotes) chooses the folder, `/NS` creates no
  shortcuts.
- It speaks Russian if Windows does, and English otherwise. The uninstaller uses the same language.
- If Recadra is running, it is closed first. A recording is completed before that.
- WebView2 is only downloaded if it is missing, which should not happen on Windows 11.
- "Delete the application data" in the uninstaller removes settings, scenes, logs and stream
  keys. Without it, they stay for the next installation. `/S /DELETEAPPDATA` does it without
  questions.

## Version number

Change it in `Cargo.toml`, `src-tauri/tauri.conf.json` and `package.json`, and describe the
version in `CHANGELOG.md`.

## Publishing on GitHub

1. Commit everything, and add a tag: `git tag v<version>`. Push `main` and the tag.
2. Create a release for the tag. Its text comes from `CHANGELOG.md`.
3. Add the two packages and `SHA256SUMS.txt` from `target/package`, without changing their names.
4. Compare the checksums that GitHub shows for the files with `SHA256SUMS.txt`.

## Signing

The files are not signed, because that needs a certificate of the publisher. Windows SmartScreen
therefore warns before the first start. With a certificate, add `certificateThumbprint`,
`digestAlgorithm` and `timestampUrl` to `bundle.windows` in `src-tauri/tauri.package.json`.
The Tauri CLI then signs the program, the uninstaller and the installer. This was not tested.

## Licenses

Recadra is under the MIT License (`LICENSE`).

H.264, HEVC and AAC are covered by patents in some countries. The software licenses do not
include them. Ask for legal advice before a commercial release.

**Duties when you publish the packages**

- **FFmpeg, LGPL 3.** The packages contain five unchanged DLL files, both license texts, and
  `licenses/FFmpeg.txt` with the source code and the way to replace the files. Keep all of
  them. The links lead to the exact version. If they disappear, you have to offer the
  source code yourself.
- **Libraries inside of FFmpeg.** The build contains about 80 further libraries and 190 Rust
  components under BSD, MIT, LGPL, MPL and similar licenses. The archive from BtbN has no notices
  for them. `scripts/collect-ffmpeg-licenses.mjs` collects them from the exact versions in the
  build and writes `assets/licenses/FFmpeg libraries.txt`. Run it when `scripts/fetch-ffmpeg.ps1`
  gets a new version. It stops if there is a library that it does not know.
- **Rust and npm components.** `scripts/collect-licenses.mjs` writes all texts into the folder
  `licenses`. Five components use MPL 2.0. They are unchanged, and the list links to their
  source code.
- **NVIDIA, Intel and AMD.** The packages contain none of their files. The encoders are part of
  the graphics drivers.
- **Fonts, icons, pictures.** The interface uses the fonts of Windows. The icons are from Lucide
  (ISC). The logo was drawn for this project.
- **Rust standard library.** Its notices come from the installed Rust compiler.

FFmpeg builds with `--enable-gpl` or `--enable-nonfree` must not be shipped together with
Recadra, unless Recadra itself gets a matching license. Users may choose such a build
on their own computer in Settings > Advanced.
