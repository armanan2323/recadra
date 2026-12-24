import { createStore, useStore } from "zustand";
import type { AppStatus } from "../bindings/AppStatus";
import type { InputStatus } from "../bindings/InputStatus";
import type { LevelReport } from "../bindings/LevelReport";
import type { SourceState } from "../bindings/SourceState";
import * as commands from "../bindings/commands";

const STATUS_INTERVAL_MS = 250;
const LEVELS_INTERVAL_MS = 40;

/** How long late frames stay highlighted. */
const LATE_MS = 10_000;

interface Measured {
  status: AppStatus | null;
  /** When frames were late the last time. */
  lateAt: number | null;
}

const store = createStore<Measured>(() => ({ status: null, lateAt: null }));

/** Reads a part of the measurements. They are not available during the first moment. */
export function useStatus<T>(select: (status: AppStatus | null) => T): T {
  return useStore(store, (state) => select(state.status));
}

export const currentStatus = (): AppStatus | null => store.getState().status;

export function setStatus(status: AppStatus): void {
  store.setState(({ status: before, lateAt }) => {
    const late = before !== null && status.engine.graphics.lagged > before.engine.graphics.lagged;
    return { status, lateAt: late ? performance.now() : lateAt };
  });
}

/** Frames were late just now, not only at some time since the start. */
export const useLateNow = (): boolean =>
  useStore(store, ({ lateAt }) => lateAt !== null && performance.now() - lateAt < LATE_MS);

/** Asks for the status at once, for example after a button was pressed. */
export async function refreshStatus(): Promise<void> {
  try {
    setStatus(await commands.status());
  } catch {
    // The next regular request shows whether there is a lasting problem.
  }
}

type LevelListener = (report: LevelReport) => void;
const listeners = new Set<LevelListener>();

/** Levels change too often for React, so meters draw them on their own. */
export function onLevels(listener: LevelListener): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Repeats a request with one on its way at most, and rests while nobody can see it. */
function poll(request: () => Promise<void>, interval: number): () => void {
  let stopped = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const next = async () => {
    const started = performance.now();
    if (!document.hidden) {
      try {
        await request();
      } catch {
        // Shown elsewhere: commands that the user starts fail in the same way.
      }
    }
    if (!stopped) {
      timer = setTimeout(() => void next(), Math.max(5, interval - (performance.now() - started)));
    }
  };
  void next();
  return () => {
    stopped = true;
    clearTimeout(timer);
  };
}

/** Starts reading measurements and sound levels. */
export function startPolling(): () => void {
  const stopStatus = poll(async () => setStatus(await commands.status()), STATUS_INTERVAL_MS);
  const stopLevels = poll(async () => {
    const report = await commands.levels();
    listeners.forEach((listener) => listener(report));
  }, LEVELS_INTERVAL_MS);
  return () => {
    stopStatus();
    stopLevels();
  };
}

/** State of the picture of a source. */
export function useSourceState(source: string | undefined): SourceState | undefined {
  return useStatus((s) => s?.engine.graphics.sources.find((x) => x.source === source));
}

/** A source is only as good as its worst part, so problems come first. */
export function sourceStatus(status: AppStatus | null, source: string): InputStatus | null {
  const picture = status?.engine.graphics.sources.find((s) => s.source === source)?.status;
  const sound = status?.engine.audio.find((s) => s.source === source)?.status;
  const rank = { failed: 3, waiting: 2, starting: 1, live: 0 };
  const known = [picture, sound].filter((s) => s !== undefined);
  known.sort((a, b) => rank[b.state] - rank[a.state]);
  return known[0] ?? null;
}
