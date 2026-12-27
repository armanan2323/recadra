import { useCallback, useEffect, useState } from "react";
import { said } from "../lib/text";
import { messageOf } from "./notices";

export interface Loaded<T> {
  /** The last result. It stays visible while a newer one is loading. */
  value: T | null;
  loading: boolean;
  error: string | null;
  reload: () => void;
}

/**
 * Reads something like a list of devices, and again when `trigger` changes or the user
 * returns to the window. `load` must stay the same function between renders.
 */
export function useLoaded<T>(load: () => Promise<T>, trigger: unknown = null): Loaded<T> {
  const [state, setState] = useState<{ value: T | null; error: string | null; round: number }>({
    value: null,
    error: null,
    round: -1,
  });
  const [round, setRound] = useState(0);
  const reload = useCallback(() => setRound((n) => n + 1), []);
  useEffect(() => {
    let current = true;
    load().then(
      (value) => current && setState({ value, error: null, round }),
      (error: unknown) => current && setState({ value: null, error: messageOf(error), round }),
    );
    return () => {
      current = false;
    };
  }, [load, trigger, round]);
  useEffect(() => {
    window.addEventListener("focus", reload);
    return () => window.removeEventListener("focus", reload);
  }, [reload]);
  const error = state.error && said(state.error);
  return { value: state.value, error, loading: state.round !== round, reload };
}
