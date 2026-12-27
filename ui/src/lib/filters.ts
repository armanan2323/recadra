import type { FilterKind } from "../bindings/FilterKind";
import type { FilterTarget } from "../bindings/FilterTarget";
import type { PluginInfo } from "../bindings/PluginInfo";
import { FILTER_DEFAULTS } from "../bindings/defaults";
import type { Plain } from "./text";

export type FilterType = FilterKind["type"];
export type BuiltInFilter = Exclude<FilterType, "plugin">;

/** A number that a filter lets the user change. */
export interface FilterParam {
  key: string;
  label: Plain;
  min: number;
  max: number;
  step: number;
  unit?: string;
  /** Shown value for each stored one, for example to show 0.4 as 40. */
  factor?: number;
}

export interface FilterInfo {
  label: Plain;
  description: Plain;
  target: FilterTarget;
  params: FilterParam[];
}

const share = (key: string, label: Plain, min = 0, max = 1): FilterParam => ({
  key,
  label,
  min,
  max,
  step: 0.01,
  unit: "%",
  factor: 100,
});
const ms = (key: string, label: Plain, min: number, max: number): FilterParam => ({
  key,
  label,
  min,
  max,
  step: 1,
  unit: "ms",
});
const db = (key: string, label: Plain, min: number, max: number): FilterParam => ({
  key,
  label,
  min,
  max,
  step: 0.5,
  unit: "dB",
});

/** Limits are those of `crates/recadra-scenes/src/filter.rs`. */
export const FILTERS: Record<BuiltInFilter, FilterInfo> = {
  chroma_key: {
    label: "Chroma key",
    description: "Makes a background color transparent, for example a green screen.",
    target: "video",
    params: [
      share("similarity", "Similarity", 0.01),
      share("smoothness", "Smoothness"),
      share("spill", "Spill reduction"),
    ],
  },
  color_correction: {
    label: "Color correction",
    description: "Adjusts brightness, contrast and colors.",
    target: "video",
    params: [
      share("brightness", "Brightness", -1),
      share("contrast", "Contrast", -1),
      share("saturation", "Saturation", -1, 2),
      { key: "gamma", label: "Gamma", min: -2, max: 2, step: 0.01 },
      { key: "hue", label: "Hue", min: -180, max: 180, step: 1, unit: "°" },
      share("opacity", "Opacity"),
    ],
  },
  sharpen: {
    label: "Sharpen",
    description: "Makes edges clearer.",
    target: "video",
    params: [share("amount", "Amount")],
  },
  noise_suppression: {
    label: "Noise suppression",
    description:
      "Lowers steady noise such as fans behind a voice. It does not replace a quiet room.",
    target: "audio",
    params: [share("strength", "Strength")],
  },
  noise_gate: {
    label: "Noise gate",
    description: "Silences the sound while it is quieter than a limit.",
    target: "audio",
    params: [
      db("open_db", "Open above", -96, 0),
      db("close_db", "Close below", -96, 0),
      ms("attack_ms", "Attack", 0.1, 1000),
      ms("hold_ms", "Hold", 0, 5000),
      ms("release_ms", "Release", 1, 5000),
    ],
  },
  compressor: {
    label: "Compressor",
    description: "Evens out loud and quiet parts.",
    target: "audio",
    params: [
      db("threshold_db", "Threshold", -60, 0),
      { key: "ratio", label: "Ratio", min: 1, max: 32, step: 0.5, unit: ": 1" },
      ms("attack_ms", "Attack", 0.1, 500),
      ms("release_ms", "Release", 1, 2000),
      db("output_gain_db", "Output gain", -32, 32),
    ],
  },
  expander: {
    label: "Expander",
    description: "Lowers what is already quiet, more gently than a gate.",
    target: "audio",
    params: [
      db("threshold_db", "Threshold", -60, 0),
      { key: "ratio", label: "Ratio", min: 1, max: 20, step: 0.5, unit: ": 1" },
      ms("attack_ms", "Attack", 0.1, 500),
      ms("release_ms", "Release", 1, 2000),
      db("output_gain_db", "Output gain", -32, 32),
    ],
  },
  limiter: {
    label: "Limiter",
    description: "Keeps the sound below a peak level.",
    target: "audio",
    params: [db("threshold_db", "Highest level", -60, 0), ms("release_ms", "Release", 1, 1000)],
  },
  high_pass: {
    label: "High-pass",
    description: "Removes rumble below a frequency.",
    target: "audio",
    params: [
      { key: "frequency_hz", label: "Frequency", min: 20, max: 1000, step: 5, unit: "Hz" },
    ],
  },
  gain: {
    label: "Gain",
    description: "Makes the sound louder or quieter before the following filters.",
    target: "audio",
    params: [db("db", "Gain", -30, 30)],
  },
};

export const BUILT_IN = Object.keys(FILTERS) as BuiltInFilter[];

export function defaultFilter(type: BuiltInFilter): FilterKind {
  const kind = FILTER_DEFAULTS.find((k) => k.type === type);
  if (!kind) throw new Error(`There are no default settings for ${type}.`);
  return structuredClone(kind);
}

/** Plugins that can be added as a filter. */
export const usablePlugins = (plugins: PluginInfo[]): PluginInfo[] =>
  plugins.filter((p) => p.enabled && p.manifest?.kind === "audio_filter" && !p.problem);

export function pluginFilter(plugin: PluginInfo): FilterKind {
  const params = plugin.manifest?.params ?? [];
  return {
    type: "plugin",
    settings: {
      plugin_id: plugin.id,
      params: Object.fromEntries(params.map((p) => [p.id, p.default])),
    },
  };
}
