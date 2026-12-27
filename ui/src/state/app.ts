import { createStore, useStore } from "zustand";
import type { AppEvent } from "../bindings/AppEvent";
import type { Notice } from "../bindings/Notice";
import type { Snapshot } from "../bindings/Snapshot";
import * as commands from "../bindings/commands";
import { subscribe } from "../ipc";
import { setLanguage } from "../lib/text";

/** What the application has told the user interface. Only events change it. */
export interface AppData extends Omit<Snapshot, "notices"> {
  /** Grows when devices are connected or removed, so that lists are read again. */
  deviceChanges: number;
}

/** Tells the texts which language they need. Has to happen before anything is drawn. */
const applyLanguage = ({ language }: AppData["settings"], { system_language }: AppData["app"]) =>
  setLanguage(language ?? system_language);

/** Changes that are not kept as state. */
export interface Signals {
  notice: (notice: Notice) => void;
  closeRequested: () => void;
}

const store = createStore<{ data: AppData | null }>(() => ({ data: null }));

function loaded(data: AppData | null): AppData {
  if (!data) throw new Error("The state of the application is not available yet.");
  return data;
}

/** Reads a part of the state. The selected value must not be a new object every time. */
export function useApp<T>(select: (data: AppData) => T): T {
  return useStore(store, (state) => select(loaded(state.data)));
}

/** The current state for event handlers. */
export const app = (): AppData => loaded(store.getState().data);

export function applyEvent(data: AppData, event: AppEvent, signals: Signals): AppData {
  // The snapshot already contains older changes.
  if (event.revision <= data.revision) return data;
  const next = { ...data, revision: event.revision };
  const { change } = event;
  switch (change.type) {
    case "settings":
      applyLanguage(change.data, data.app);
      return { ...next, settings: change.data };
    case "profile":
      return { ...next, profile: change.data };
    case "profiles":
      return { ...next, profiles: change.data };
    case "scenes":
      return { ...next, scenes: change.data };
    case "collections":
      return { ...next, collections: change.data };
    case "library":
      return { ...next, library: change.data };
    case "encoders":
      return { ...next, encoders: change.data };
    case "plugins":
      return { ...next, plugins: change.data };
    case "hotkeys":
      return { ...next, hotkeys: change.data };
    case "devices":
      return { ...next, deviceChanges: data.deviceChanges + 1 };
    case "notice":
      signals.notice(change.data);
      return next;
    case "close_requested":
      signals.closeRequested();
      return next;
  }
}

/** Replaces the state. Tests use it to start from a known one. */
export function load(snapshot: Snapshot): void {
  const { notices, ...rest } = snapshot;
  applyLanguage(rest.settings, rest.app);
  store.setState({ data: { ...rest, deviceChanges: 0 } });
}

/** Loads the state and keeps it up to date. */
export async function connect(signals: Signals): Promise<void> {
  // Changes can arrive before the snapshot does.
  let early: AppEvent[] | null = [];
  const receive = (event: AppEvent) => {
    if (early) early.push(event);
    else store.setState((state) => ({ data: applyEvent(loaded(state.data), event, signals) }));
  };
  await subscribe(receive);
  const snapshot = await commands.snapshot();
  load(snapshot);
  const events = early;
  early = null;
  events.forEach(receive);
  snapshot.notices.forEach((notice) => signals.notice(notice));
}
