# Plugins

A plugin for Recadra is a WebAssembly module with a short description. Version 2 of
the interface supports one kind of plugin: audio filters. They appear in the list of audio
filters of every source.

Plugins for OBS Studio do not work in Recadra. They are native programs with full
access to the computer, and Recadra does not load native plugins.

## What a plugin can do

| | |
|---|---|
| Sound of the sources it was added to | read and change |
| Log of Recadra | write short messages, only with the permission `log` |
| Files, network, clock, other sources, stream keys | no access |

The module runs in an interpreter ([wasmi](https://github.com/wasmi-labs/wasmi)) inside
Recadra. It cannot call anything that Recadra does not offer. A module that asks
for other functions is refused.

Limits:

| | |
|---|---|
| Memory | 16 MB |
| Computing time per 10 ms of sound | 1 million instructions, about 2 ms |
| Computing time for starting | 20 million instructions |
| Size of the module | 8 MB |
| Log messages per instance | 50, each up to 200 bytes |
| Settings | 32 |

## When a plugin fails

A plugin that crashes, needs too much time, accesses memory that does not exist or
produces invalid sound (NaN or infinity) is switched off for that source. The sound passes
through unchanged, and recordings and streams continue. Settings > Plugins shows the
reason. Changing a setting of the filter starts the plugin again.

The sandbox protects the computer and the recording. It cannot judge the sound itself: a
plugin may make a source silent or loud. A limiter after the plugin protects against
loudness.

## Installing

Open Settings > Plugins, choose Install and select the file `plugin.json` of the plugin.
Recadra shows the name, version and permissions, tests the plugin with silence and
copies it into its plugin folder. New plugins are switched off until you switch them on.

## Files

```
com.example.tremolo\
  plugin.json
  tremolo.wasm
```

`plugin.json`:

| Field | Required | Meaning |
|---|---|---|
| `api` | yes | Version of the interface, `2` |
| `id` | yes | Unique name such as `com.example.tremolo`: lowercase letters, digits, hyphens, at least one dot |
| `name`, `version` | yes | Shown to the user |
| `author`, `description`, `license` | no | Shown to the user |
| `kind` | yes | `audio_filter` |
| `module` | yes | Name of the `.wasm` file in the same folder |
| `permissions` | no | `["log"]` or empty |
| `params` | no | Settings, see below |

A setting has `id`, `name`, `min`, `max` and `default`, and optionally `unit` and `step`.

## Functions of the module

All functions use the C calling convention. The module exports its memory as `memory`.

| Function | Meaning |
|---|---|
| `recadra_api_version() -> i32` | Returns `2`. |
| `recadra_init(sample_rate: f32, channels: i32, max_frames: i32) -> i32` | Called once, before the others. Returns 0 if the format is supported. |
| `recadra_buffer(channel: i32) -> i32` | Address of a buffer for `max_frames` samples of 32-bit float, aligned to 4 bytes. Asked once per channel after `recadra_init`. |
| `recadra_set_param(index: i32, value: f32)` | Changes a setting. The index is the position in `params`. Called for every setting before the first sound, and after changes. |
| `recadra_process(frames: i32)` | Changes the samples in the buffers, at most `max_frames` per channel. |
| `recadra_latency() -> i32` | Optional. Delay in samples that the filter adds. Recadra delays the other sources accordingly. |

With the permission `log`, the module can import `log(pointer: i32, length: i32)` from the
module `recadra`. The text is UTF-8.

The format is currently 48,000 Hz with 1, 2, 6 or 8 channels and up to 480 samples per
call. Do not rely on these numbers; use the values given to `recadra_init`.

## Example

`examples/plugins/tremolo` is a complete plugin in Rust without dependencies.

```powershell
rustup target add wasm32-unknown-unknown
```

```powershell
.\scripts\build-example-plugin.ps1
```

Then install `examples\plugins\tremolo\plugin.json` in Recadra.

## Compatibility

The number `api` changes only when existing plugins would stop working. Recadra
refuses plugins with another number and says so, instead of running them with wrong
assumptions. New optional functions can be added without a new number.

Version 1 belongs to version 0.2.0 of the program, when its name was Rift Studio. To bring such a
plugin to version 2, write `recadra` instead of `rift` in the names of the functions and of the
imported module, and change the number.
