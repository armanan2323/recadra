/** Opens everything in Russian and looks for words that are still in English. */
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import type { AppStatus } from "../bindings/AppStatus";
import type { FilterKind } from "../bindings/FilterKind";
import type { InputStatus } from "../bindings/InputStatus";
import type { JobInfo } from "../bindings/JobInfo";
import type { NetworkStatus } from "../bindings/NetworkStatus";
import type { Notice } from "../bindings/Notice";
import type { PluginManifest } from "../bindings/PluginManifest";
import type { RecordingEntry } from "../bindings/RecordingEntry";
import type { ServerStatus } from "../bindings/ServerStatus";
import type { Snapshot } from "../bindings/Snapshot";
import { openMenu, useMenu } from "../components/Menu";
import { BUILT_IN, FILTERS, defaultFilter } from "../lib/filters";
import { itemMenu, globalAudioMenu, sceneMenu } from "../lib/menus";
import { ADDABLE, SOURCE_TYPES, defaultKind, hasAudio } from "../lib/sources";
import { setLanguage } from "../lib/text";
import { recordingMenu } from "../panels/Session";
import { load } from "../state/app";
import { showNotice, useNotices } from "../state/notices";
import { setStatus } from "../state/status";
import {
  DEFAULT_SIZES,
  type DialogRequest,
  type InspectorTab,
  type SettingsPage,
  inspect,
  openDialog,
  useView,
} from "../state/view";
import { backend } from "../test/backend";
import { SAME, englishTexts } from "../test/english";
import { item, sampleSnapshot, sampleStatus, session, source } from "../test/sample";

const english = () => englishTexts(SAME);

const NAMES: Record<string, string> = { s1: "Стол", s2: "Перерыв" };
const FULL = "The disk is almost full. Recording was stopped to keep the file intact.";

const plugin: PluginManifest = {
  api: 1,
  id: "ru",
  name: "Дрожание",
  version: "1.0",
  author: "Автор",
  description: "Меняет громкость.",
  license: "MIT",
  kind: "audio_filter",
  module: "",
  permissions: ["log"],
  params: [{ id: "speed", name: "Скорость", unit: "Hz", min: 1, max: 9, default: 5, step: 1 }],
};

const recording = (id: string, state: RecordingEntry["state"], note: string | null): RecordingEntry => ({
  id,
  path: `D:\\Видео\\${id}.mkv`,
  started_at: "2026-12-26T10:00:00Z",
  duration_ms: 600_000,
  size_bytes: 1_000_000,
  video: { codec: "H.264", encoder: "", size: { width: 1920, height: 1080 }, fps: 60 },
  state,
  note,
});

const jobs: JobInfo[] = [
  { id: 1, kind: "clip", recording: "1", state: { state: "running", progress: 0.4 } },
  { id: 2, kind: "convert", recording: "1", state: { state: "running", progress: null } },
  { id: 3, kind: "repair", recording: "2", state: { state: "failed", reason: FULL } },
  { id: 4, kind: "clip", recording: "2", state: { state: "done", path: "D:\\клип.mp4" } },
  { id: 5, kind: "convert", recording: "3", state: { state: "cancelled" } },
];

/** One source of each type with all filters that fit, in Russian. */
function russianSnapshot(): Snapshot {
  const snapshot = sampleSnapshot();
  snapshot.app.system_language = "ru";
  snapshot.profile.profile.name = "Основной";
  snapshot.profile.profile.audio.track_names = ["1", "2", "3", "4", "5", "6"];
  snapshot.profiles = [
    { id: "p1", name: "Основной" },
    { id: "p2", name: "Второй" },
  ];
  snapshot.collections = [
    { id: "c1", name: "Сцены" },
    { id: "c2", name: "Другие" },
  ];
  const { collection } = snapshot.scenes;
  collection.name = "Сцены";
  collection.sources = ADDABLE.map((type, index) => {
    const kind = defaultKind(type);
    if (kind.type === "text") kind.settings.text = "Текст";
    const made = source(type, `Источник ${index + 1}`, kind);
    const target = SOURCE_TYPES[type].video ? "video" : "audio";
    const kinds: FilterKind[] = BUILT_IN.filter((f) => FILTERS[f].target === target).map(defaultFilter);
    if (hasAudio(made)) {
      kinds.push({ type: "plugin", settings: { plugin_id: "ru", params: {} } });
      kinds.push({ type: "plugin", settings: { plugin_id: "7", params: {} } });
    }
    made.filters = kinds.map((k, n) => ({ id: `${type}-${n}`, name: `Фильтр ${n}`, enabled: true, ...k }));
    return made;
  });
  collection.global_audio = ["audio_input"];
  const [first] = collection.scenes;
  if (first) {
    first.items = ADDABLE.filter((type) => type !== "audio_input").map((type) => item(`i-${type}`, type));
    first.items.push(item("i-locked", "text"));
    Object.assign(first.items.at(-1) ?? {}, { locked: true, visible: false });
  }
  for (const scene of collection.scenes) scene.name = NAMES[scene.id] ?? "";
  snapshot.library.entries = [
    recording("1", "complete", null),
    recording("2", "interrupted", "Repaired as 5.mkv."),
    recording("3", "failed", FULL),
    recording("4", "recording", null),
  ];
  snapshot.plugins = [
    { id: "ru", manifest: plugin, enabled: true, problem: null },
    { id: "7", manifest: null, enabled: false, problem: "The file plugin.json is not valid." },
  ];
  snapshot.encoders.reports[0] = {
    id: "h264_nvenc",
    name: "NVIDIA NVENC H.264",
    codec: "h264",
    family: "nvenc",
    hardware: true,
    has_presets: true,
    state: "failed",
    reason: "Needs an NVIDIA graphics card with NVENC for this codec.",
  };
  snapshot.encoders.reports.push({
    id: "libx264",
    name: "x264 (software)",
    codec: "h264",
    family: "x264",
    hardware: false,
    has_presets: true,
    state: "available",
    fps: 200,
  });
  return snapshot;
}

const network: NetworkStatus = {
  phase: "live",
  sent_bytes: 5_000_000,
  sent_kbps: 6000,
  dropped: 3,
  congestion: 0.2,
  interruptions: 1,
  attempt: 0,
  max_attempts: 20,
  retry_in_ms: null,
  problem: null,
};
const lost = { attempt: 2, retry_in_ms: 4000, problem: "The connection to the server was lost." };
const server = (number: number, change: Partial<NetworkStatus>): ServerStatus => ({
  address: `rtmp://${number}.1.1.1`,
  secure: number === 1,
  network: { ...network, ...change },
});

type State = (status: AppStatus) => void;

const live = (servers: ServerStatus[]): State => (status) => {
  status.recorder = {
    phase: "recording",
    recording: {
      id: "4",
      path: "D:\\4.mkv",
      output: session(65_000),
      free_bytes: 1_000_000_000,
      low_space: true,
    },
  };
  status.streamer = { phase: "live", stream: { servers, encoder: "libx264", output: session(65_000) } };
  status.replay = {
    phase: "on",
    length_ms: 12_000,
    memory_bytes: 9_000_000,
    saving: false,
    output: session(12_000),
  };
  status.jobs = jobs;
};

const STATES: Record<string, State> = {
  idle: () => undefined,
  "without a graphics card and space": (status) => {
    status.engine.graphics.problem = "The graphics device could not be opened.";
    status.free_bytes = 100_000_000;
    status.load = null;
  },
  starting: (status) => {
    status.recorder.phase = "starting";
    status.streamer.phase = "connecting";
    status.replay.phase = "starting";
  },
  finishing: (status) => {
    live([server(1, {})])(status);
    status.recorder.phase = "finishing";
    status.streamer.phase = "stopping";
    status.replay.phase = "stopping";
  },
  live: live([server(1, {})]),
  "live on two servers": live([server(1, {}), server(2, { phase: "connecting" })]),
  "live on one of two servers": live([server(1, {}), server(2, { phase: "reconnecting", ...lost })]),
  "without a connection": live([server(1, { phase: "reconnecting", ...lost, retry_in_ms: null })]),
  "with a failed server": live([server(1, {}), server(2, { phase: "failed", problem: lost.problem })]),
  paused: (status) => {
    live([server(1, { phase: "failed", problem: lost.problem })])(status);
    status.recorder.phase = "paused";
    status.replay.saving = true;
  },
};

const INPUTS: InputStatus[] = [
  { state: "live" },
  { state: "starting" },
  { state: "waiting", reason: "Waiting for a program that fills the screen." },
  { state: "failed", reason: FULL },
];

const settled = () => act(async () => await new Promise((done) => setTimeout(done, 0)));

/** Shows the window in one state. */
async function start(state: State = () => undefined, input: InputStatus = { state: "live" }) {
  const snapshot = russianSnapshot();
  load(snapshot);
  const status = sampleStatus();
  const { sources } = snapshot.scenes.collection;
  status.engine.graphics.adapter = "Видеокарта";
  status.engine.graphics.sources = sources
    .filter((s) => SOURCE_TYPES[s.type].video || s.type === "media")
    .map((s) => ({
      source: s.id,
      status: input,
      size: { width: 640, height: 360 },
      media:
        s.type === "media"
          ? { phase: "playing", position_ms: 5000, duration_ms: 60_000, has_video: true, has_audio: true }
          : null,
    }));
  status.engine.audio = sources.filter(hasAudio).map((s) => ({
    source: s.id,
    status: input,
    device: { id: "1", name: "Микрофон", format: "48000 Hz, 1 channel" },
    monitor_blocked: true,
    filter_problems: [["7", "This plugin is not installed."]],
  }));
  state(status);
  setStatus(status);
  render(<App />);
  await settled();
  return snapshot;
}

beforeEach(() => {
  useView.setState({ selection: null, side: "session", dialogs: [], sizes: DEFAULT_SIZES, renaming: null });
  useNotices.setState({ list: [] });
  useMenu.setState({ menu: null });
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
  const size = { width: 1920, height: 1080 };
  backend.on("displays", () => [
    { id: "1", name: "Экран", x: 0, y: 0, ...size, refresh_hz: 60, scale: 1, primary: true },
  ]);
  backend.on("windows", () => [
    { target: { title: "Окно", class: "", exe: "" }, size, minimized: true, fullscreen: false },
  ]);
  backend.on("cameras", () => [{ id: "1", name: "Камера" }]);
  backend.on("camera_formats", () => [{ size, fps: { num: 30, den: 1 } }]);
  backend.on("audio_devices", ({ flow }) => [{ id: "1", name: "Динамики", flow, is_default: true }]);
  backend.on("fonts", () => ["Segoe UI"]);
  backend.on("check_hotkeys", () => []);
  backend.on("missing_recordings", () => ["2"]);
  backend.on("clip_source", () => ({ duration_ms: 600_000, size, fps: 60, tracks: ["", "Голос"] }));
  backend.on("logs", () => []);
  backend.on("diagnostics", () => "");
  backend.on("adapters", () => [
    {
      index: 0,
      name: "1",
      vendor: "intel",
      dedicated_memory_mb: 0,
      outputs: 1,
      drives_primary: true,
      is_software: false,
      driver: "",
    },
  ]);
});
afterEach(() => setLanguage("en"));

describe("no English is left in", () => {
  it("what this test looks at, or it would find it", async () => {
    await start();
    setLanguage("en");
    expect(english()).toEqual([]);
    act(() => openDialog({ type: "about" }));
    expect(english().length).toBeGreaterThan(2);
  });

  it.each(Object.entries(STATES))("the window when it is %s", async (_, state) => {
    await start(state);
    expect(english()).toEqual([]);
  });

  it("messages", async () => {
    await start();
    const actions: Notice["action"][] = [
      { type: "reveal_recording", recording: "1" },
      { type: "repair_recording", recording: "2" },
      { type: "reveal_file", file: 1 },
    ];
    const levels = ["info", "success", "warning", "error"] as const;
    act(() =>
      levels.forEach((level, index) =>
        showNotice({
          level,
          message: `${index}.mkv was moved or deleted.`,
          detail: FULL,
          action: actions[index] ?? null,
        }),
      ),
    );
    await settled();
    expect(english()).toEqual([]);
  });

  it.each(ADDABLE)("the properties of a source of the type %s", async (type) => {
    const tabs: InspectorTab[] = ["settings", "position", "filters", "sound"];
    for (const input of INPUTS) {
      await start(undefined, input);
      for (const place of type === "audio_input" ? [null] : [`i-${type}`]) {
        for (const tab of tabs) {
          act(() => inspect({ source: type, item: place }, tab));
          await settled();
          document
            .querySelectorAll<HTMLElement>(".filter [aria-expanded=false], .filter-head [aria-expanded=false]")
            .forEach((toggle) => act(() => toggle.click()));
          expect(english()).toEqual([]);
        }
      }
      cleanup();
    }
  });

  const pages: SettingsPage[] = [
    "general",
    "recording",
    "streaming",
    "video",
    "audio",
    "encoders",
    "hotkeys",
    "plugins",
    "advanced",
  ];
  const dialogs: DialogRequest[] = [
    ...pages.map((page): DialogRequest => ({ type: "settings", page })),
    { type: "add_source" },
    { type: "recordings" },
    { type: "clip", recording: "1" },
    { type: "diagnostics", tab: "performance" },
    { type: "diagnostics", tab: "log" },
    { type: "diagnostics", tab: "report" },
    { type: "shortcuts" },
    { type: "about" },
    { type: "welcome" },
    { type: "close" },
  ];
  it.each(dialogs.map((d) => [Object.values(d).join(" "), d] as const))("the dialog %s", async (_, dialog) => {
    await start(live([server(1, {}), server(2, {})]));
    act(() => openDialog(dialog));
    await settled();
    expect(document.querySelector("[role=dialog], [role=alertdialog]")).toBeTruthy();
    expect(english()).toEqual([]);
    // Switches and choices show more settings.
    for (const input of document.querySelectorAll<HTMLElement>(
      "[role=dialog] [role=switch], [role=dialog] input[type=radio], [role=dialog] [role=radio]",
    )) {
      if (input.isConnected) act(() => input.click());
      await settled();
      expect(english()).toEqual([]);
    }
  });

  it("menus", async () => {
    const { scenes, library } = await start();
    for (const button of document.querySelectorAll<HTMLElement>("[aria-haspopup=menu]")) {
      act(() => button.click());
      await settled();
      expect(english()).toEqual([]);
      act(() => useMenu.setState({ menu: null }));
    }
    const { collection } = scenes;
    const [scene] = collection.scenes;
    const menus = [
      ...(scene ? [sceneMenu(scene)] : []),
      ...collection.sources.map(globalAudioMenu),
      ...(scene?.items ?? []).flatMap((place) => {
        const shown = collection.sources.find((s) => s.id === place.source_id);
        return shown ? [itemMenu(place, shown)] : [];
      }),
      ...library.entries.flatMap((entry) => [recordingMenu(entry), recordingMenu(entry, true)]),
    ];
    const show = (entries: (typeof menus)[number]) => {
      const anchor = document.body.getBoundingClientRect();
      act(() => openMenu({ label: "Меню", entries, anchor, align: "start", owner: null, focusFirst: false }));
      expect(document.querySelectorAll("[role=menu] *").length).toBeGreaterThan(0);
      expect(english()).toEqual([]);
      for (const entry of entries) if (entry !== "line" && entry.items) show(entry.items);
    };
    menus.forEach(show);
  });
});
