# Capture and encoding on real devices

What Windows, FFmpeg and the devices can do, and what was measured on the development computer:
Intel Core i5-12500H with Iris Xe, NVIDIA GeForce RTX 3050 Laptop (4 GB), 16 GB of memory,
one display with 1920x1080 at 144 Hz that belongs to the Intel graphics.

## Capture

| Method | Used for | Pointer | Closing and new sizes | Limits |
|---|---|---|---|---|
| Windows Graphics Capture | Displays (first choice), windows, games | Optional | Noticed | Minimized windows deliver nothing |
| Desktop Duplication | Displays, if chosen or if the first method fails | Drawn by Rift Studio | Noticed | Only on the graphics card that Windows assigned to the display |
| Media Foundation | Cameras | | Noticed | One program at a time for many cameras |
| WASAPI | Microphones, and playback devices as "desktop audio" | | Follows the default device if wanted | Shared mode only |

Windows does not tell Windows Graphics Capture when a window was closed unless the thread
handles messages, so Rift Studio asks for the window itself. After a change of the size, the
capture starts again when the size has been stable for 100 ms.

## Encoders

An encoder appears in the settings only after it has encoded a short test on this computer. The
test runs in a separate process, so a faulty driver cannot stop Rift Studio. The results
are kept until the driver, the graphics card or FFmpeg changes.

| Encoder | FFmpeg name | On the development computer |
|---|---|---|
| NVIDIA H.264 | `h264_nvenc` | Works |
| NVIDIA HEVC | `hevc_nvenc` | Works |
| NVIDIA AV1 | `av1_nvenc` | Not offered: the RTX 3050 cannot do it |
| Intel H.264 | `h264_qsv` | Works |
| Intel HEVC | `hevc_qsv` | Works |
| Intel AV1 | `av1_qsv` | Not offered: Iris Xe cannot do it |
| AMD H.264, HEVC, AV1 | `h264_amf`, `hevc_amf`, `av1_amf` | Not offered: no AMD graphics card |
| Windows H.264 | `h264_mf` | Works |
| OpenH264 | `libopenh264` | Works |
| SVT-AV1 | `libsvtav1` | Works, but not fast enough for 1080p60 |
| x264, x265 | `libx264`, `libx265` | Not part of the included FFmpeg. Used if you choose a build that has them |

Every encoder in the list was tested by encoding, decoding and comparing the result
(`crates/rift-encoding/tests/hardware.rs`).

Order of preference with "Automatic": the graphics card that composes the picture, then NVIDIA,
Intel, AMD and software. Encoders that were too slow in their test for the size and the frame
rate come last. The card of the main display composes the picture, unless you choose another one.

### Speed

Frames per second that each encoder reached alone, with the balanced preset. A value should be
well above the frame rate that you want.

| Encoder | 1280x720 | 1920x1080 |
|---|---|---|
| NVIDIA H.264 | 263 | 128 |
| Intel H.264 | 425 | 275 |
| Windows H.264 | 480 | 261 |
| OpenH264 | 147 | 67 |
| SVT-AV1 | | 46 |

### While a game runs

A test program took the place of the game. It filled the NVIDIA card completely, had the whole
screen, and was captured as a game. The recording had 1920x1080 at 60 frames per second and the
balanced preset. Pictures are repeated when the next one is not ready in time, which looks like
stutter.

| Picture composed on | Encoder | Frame rate of the game | Repeated pictures |
|---|---|---|---|
| Rift Studio was closed | | 100 | |
| Intel | Intel | 100 | 2 to 4 % |
| Intel | NVIDIA | 98 | 63 % |
| NVIDIA | NVIDIA | 90 | 83 % |
| NVIDIA | NVIDIA, with the game limited to 70 | 70 | 4 % |

"Automatic" chooses Intel for both on this computer. The last two lines show what to expect with
only one graphics card: limit the frame rate of the game. Real games were not measured.

## File formats

| | AAC | Opus | FLAC | PCM | H.264 | HEVC | AV1 |
|---|---|---|---|---|---|---|---|
| MKV | Yes | Yes | Yes | Yes | Yes | Yes | Yes |
| MP4 | Yes | Yes | Yes | | Yes | Yes | Yes |
| MOV | Yes | | | Yes | Yes | Yes | |

## Streaming

| | RTMP | RTMPS |
|---|---|---|
| H.264 with AAC | Tested | Tested |
| AV1 with AAC | Tested | Works the same way |
| HEVC with AAC | Not tested | Not tested |

TLS uses the implementation of Windows (Schannel) and its certificates.
