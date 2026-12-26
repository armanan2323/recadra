import { create } from "zustand";
import type { SceneItem } from "../bindings/SceneItem";
import type { Source } from "../bindings/Source";
import { app, useApp } from "./app";

/** What the user is working on. Nothing here is known to the application. */
export interface Selection {
  source: string;
  /** Place in a scene. Sources that are active in all scenes have none. */
  item: string | null;
}

export type InspectorTab = "settings" | "position" | "filters" | "sound";
export type SettingsPage =
  | "general"
  | "recording"
  | "streaming"
  | "video"
  | "audio"
  | "encoders"
  | "hotkeys"
  | "plugins"
  | "advanced";
export type DiagnosticsTab = "performance" | "log" | "report";

export interface ConfirmOptions {
  title: string;
  message: string;
  /** Text of the button that goes ahead, such as "Delete scene". */
  action: string;
  danger?: boolean;
}

export type DialogRequest =
  | { type: "settings"; page: SettingsPage }
  | { type: "add_source" }
  | { type: "recordings" }
  | { type: "clip"; recording: string }
  | { type: "diagnostics"; tab: DiagnosticsTab }
  | { type: "shortcuts" }
  | { type: "about" }
  | { type: "welcome" }
  | { type: "close" }
  | { type: "confirm"; options: ConfirmOptions; answer: (yes: boolean) => void }
  | {
      type: "name";
      title: string;
      action: string;
      value: string;
      submit: (name: string) => Promise<unknown>;
    };

export type OpenDialog = DialogRequest & { key: number };

export interface PanelSizes {
  left: number;
  right: number;
  bottom: number;
  /** Share of the left column that the scenes take. */
  scenes: number;
}

export const DEFAULT_SIZES: PanelSizes = { left: 244, right: 304, bottom: 214, scenes: 0.4 };

const SIZES_KEY = "panel-sizes";

function savedSizes(): PanelSizes {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(SIZES_KEY) ?? "null");
    if (typeof saved !== "object" || saved === null) return DEFAULT_SIZES;
    const sizes = { ...DEFAULT_SIZES };
    for (const key of Object.keys(sizes) as (keyof PanelSizes)[]) {
      const value = (saved as Partial<Record<string, unknown>>)[key];
      if (typeof value === "number" && Number.isFinite(value) && value > 0) sizes[key] = value;
    }
    return sizes;
  } catch {
    return DEFAULT_SIZES;
  }
}

interface ViewState {
  selection: Selection | null;
  /** Content of the right column. */
  side: "session" | "source";
  inspector: InspectorTab;
  dialogs: OpenDialog[];
  sizes: PanelSizes;
  /** The entry in the scene or source list whose name is being edited. */
  renaming: string | null;
}

export const useView = create<ViewState>(() => ({
  selection: null,
  side: "session",
  inspector: "settings",
  dialogs: [],
  sizes: savedSizes(),
  renaming: null,
}));

export function select(selection: Selection | null): void {
  useView.setState((view) => ({
    selection,
    side: selection ? view.side : "session",
  }));
}

/** Shows the properties of a source in the right column. */
export function inspect(selection: Selection, inspector: InspectorTab = "settings"): void {
  useView.setState({ selection, side: "source", inspector });
}

export function resizePanels(change: Partial<PanelSizes>): void {
  useView.setState((view) => ({ sizes: { ...view.sizes, ...change } }));
}

export function savePanelSizes(): void {
  localStorage.setItem(SIZES_KEY, JSON.stringify(useView.getState().sizes));
}

let lastKey = 0;

export function openDialog(request: DialogRequest): void {
  lastKey += 1;
  const dialog = { ...request, key: lastKey };
  useView.setState((view) => {
    // Messages lie above the window that caused them. Others replace each other.
    const stacks = ["confirm", "name", "close"].includes(request.type);
    if (stacks) return { dialogs: [...view.dialogs, dialog] };
    return { dialogs: [...view.dialogs.filter((d) => d.type !== request.type), dialog] };
  });
}

export function closeDialog(key: number): void {
  useView.setState((view) => ({ dialogs: view.dialogs.filter((d) => d.key !== key) }));
}

/** Asks before something that is hard to reverse. */
export function confirm(options: ConfirmOptions): Promise<boolean> {
  return new Promise((answer) => openDialog({ type: "confirm", options, answer }));
}

export interface SelectedSource {
  source: Source;
  item: SceneItem | null;
}

/** The selected source with its place in the current scene, if both still exist. */
export function findSelected(selection: Selection | null): SelectedSource | null {
  if (!selection) return null;
  const { collection } = app().scenes;
  const source = collection.sources.find((s) => s.id === selection.source);
  if (!source) return null;
  if (selection.item === null) return { source, item: null };
  const scene = collection.scenes.find((s) => s.id === collection.current_scene);
  const item = scene?.items.find((i) => i.id === selection.item);
  return item ? { source, item } : null;
}

export function useSelected(): SelectedSource | null {
  const selection = useView((v) => v.selection);
  // The search below depends on the scenes.
  useApp((a) => a.scenes);
  return findSelected(selection);
}

export const selected = (): SelectedSource | null => findSelected(useView.getState().selection);
