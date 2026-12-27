/** A small but complete state of the application for tests. */
import type { AppStatus } from "../bindings/AppStatus";
import type { Scene } from "../bindings/Scene";
import type { SceneItem } from "../bindings/SceneItem";
import type { SessionStatus } from "../bindings/SessionStatus";
import type { Snapshot } from "../bindings/Snapshot";
import type { Source } from "../bindings/Source";
import type { SourceKind } from "../bindings/SourceKind";
import { AUDIO_DEFAULTS, TRANSFORM_DEFAULTS } from "../bindings/defaults";
import { defaultKind } from "../lib/sources";

export const source = (id: string, name: string, kind: SourceKind): Source => ({
  id,
  name,
  audio: structuredClone(AUDIO_DEFAULTS),
  filters: [],
  ...kind,
});

export const item = (id: string, sourceId: string): SceneItem => ({
  id,
  source_id: sourceId,
  visible: true,
  locked: false,
  transform: structuredClone(TRANSFORM_DEFAULTS),
});

const scene = (id: string, name: string, items: SceneItem[]): Scene => ({ id, name, items });

export function sampleSnapshot(): Snapshot {
  return {
    revision: 10,
    app: {
      version: "0.1.0",
      portable: false,
      system_language: "en",
      ffmpeg: {
        version: "9.1",
        license: "LGPL version 3 or later",
        gpl: false,
        directory: "C:\\Recadra\\ffmpeg",
        configuration: "",
      },
      ffmpeg_problem: null,
    },
    settings: {
      active_profile: "p1",
      active_collection: "c1",
      theme: "dark",
      language: null,
      confirm_streaming: true,
      confirm_stop_recording: false,
      hide_from_capture: true,
      preview_enabled: true,
      snapping: true,
      snap_distance: 10,
      monitor_device_id: null,
      monitor_device_name: "",
      graphics_adapter: null,
      ffmpeg_dir: null,
      allow_path_ffmpeg: false,
      disk_warning_mb: 5000,
      disk_stop_mb: 500,
      replay_sounds: true,
      output_sounds: false,
      hotkeys: [],
      enabled_plugins: [],
      setup_finished: true,
      window: null,
      last_crash_report: null,
    },
    profile: {
      stream_keys_saved: [],
      profile: {
        id: "p1",
        name: "Default",
        video: {
          base: { width: 1920, height: 1080 },
          output: { width: 1920, height: 1080 },
          fps: { num: 60, den: 1 },
          downscale_filter: "bicubic",
          color_space: "bt709",
          color_range: "limited",
        },
        audio: {
          sample_rate: 48_000,
          channels: "stereo",
          track_names: ["Track 1", "Track 2", "Track 3", "Track 4", "Track 5", "Track 6"],
        },
        recording: {
          directory: "",
          filename: "{date} {time}",
          container: "mkv",
          video: {
            codec: "h264",
            encoder: null,
            preset: "balanced",
            rate_control: { mode: "quality", level: 22 },
            keyframe_interval_s: 2,
          },
          size: null,
          audio_codec: "aac",
          audio_kbps: 192,
          tracks: 1,
          remux_to_mp4: false,
          replay_seconds: 30,
        },
        streaming: {
          server: "",
          video: {
            codec: "h264",
            encoder: null,
            preset: "balanced",
            rate_control: { mode: "cbr", kbps: 6000 },
            keyframe_interval_s: 2,
          },
          size: null,
          audio_kbps: 160,
          audio_track: 0,
          reconnect: { enabled: true, initial_delay_s: 2, max_delay_s: 60, max_attempts: 20 },
          second: { enabled: false, server: "" },
        },
      },
    },
    profiles: [{ id: "p1", name: "Default" }],
    scenes: {
      can_undo: false,
      can_redo: false,
      collection: {
        id: "c1",
        name: "My scenes",
        scenes: [
          scene("s1", "Desktop", [item("i1", "text"), item("i2", "color")]),
          scene("s2", "Break", []),
        ],
        sources: [
          source("text", "Title", defaultKind("text")),
          source("color", "Background", defaultKind("color")),
          source("mic", "Microphone", defaultKind("audio_input")),
        ],
        current_scene: "s1",
        global_audio: ["mic"],
        transition: { kind: "cut", duration_ms: 300, color: "#000000" },
      },
    },
    collections: [{ id: "c1", name: "My scenes" }],
    library: { entries: [] },
    encoders: {
      testing: false,
      reports: [
        {
          id: "h264_nvenc",
          name: "NVIDIA NVENC H.264",
          codec: "h264",
          family: "nvenc",
          hardware: true,
          has_presets: true,
          state: "failed",
          reason: "No NVIDIA graphics card was found.",
        },
        {
          id: "libopenh264",
          name: "OpenH264",
          codec: "h264",
          family: "open_h264",
          hardware: false,
          has_presets: false,
          state: "available",
          fps: 180,
        },
      ],
    },
    plugins: [],
    hotkeys: [],
    notices: [],
  };
}

export const session = (duration_ms: number): SessionStatus => ({
  encoder: "OpenH264",
  duration_ms,
  paused: false,
  frames: Math.round((duration_ms * 60) / 1000),
  dropped: 0,
  queue: 1,
  queue_limit: 30,
  encode_ms: 4.2,
  bytes: duration_ms * 1000,
  kbps: 8000,
});

export function sampleStatus(): AppStatus {
  return {
    engine: {
      graphics: {
        adapter: "Test adapter",
        problem: null,
        canvas: { width: 1920, height: 1080 },
        scene: "s1",
        in_transition: false,
        fps: 60,
        frame_ms: 1.4,
        lagged: 0,
        sources: [
          { source: "text", status: { state: "live" }, size: { width: 400, height: 100 }, media: null },
          { source: "color", status: { state: "live" }, size: { width: 1920, height: 1080 }, media: null },
        ],
        captures_display: false,
      },
      audio: [
        {
          source: "mic",
          status: { state: "live" },
          device: { id: "m", name: "Microphone", format: "48000 Hz, 1 channel" },
          monitor_blocked: false,
          filter_problems: [],
        },
      ],
      monitor: null,
      mixer: { blocks: 0, underruns: 0, skipped: 0, rejected: 0 },
    },
    recorder: { phase: "idle", recording: null },
    streamer: { phase: "idle", stream: null },
    replay: { phase: "off", length_ms: 0, memory_bytes: 0, saving: false, output: null },
    load: {
      cpu_app: 4,
      cpu_total: 21,
      memory_app_mb: 300,
      memory_free_mb: 8000,
      gpu_render: 7,
      gpu_encode: null,
    },
    free_bytes: 200 * 1024 ** 3,
    jobs: [],
  };
}
