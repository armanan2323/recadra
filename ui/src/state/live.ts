import { useCallback, useEffect, useRef, useState } from "react";
import { showError } from "./notices";

/**
 * Sends values one after another. While one is on its way, only the newest of the
 * following ones is kept, so a fast slider never builds up a queue.
 */
export class LatestOnly<T> {
  private next: { value: T } | null = null;
  private running = false;
  private readonly send: (value: T) => Promise<unknown>;
  private readonly settled: (error: unknown) => void;

  /** `settled` is called when everything was sent, with the last error or `null`. */
  constructor(send: (value: T) => Promise<unknown>, settled: (error: unknown) => void) {
    this.send = send;
    this.settled = settled;
  }

  get idle(): boolean {
    return !this.running;
  }

  push(value: T): void {
    this.next = { value };
    if (!this.running) void this.run();
  }

  private async run(): Promise<void> {
    this.running = true;
    let failure: unknown = null;
    while (this.next) {
      const { value } = this.next;
      this.next = null;
      try {
        await this.send(value);
        failure = null;
      } catch (error) {
        failure = error;
      }
    }
    this.running = false;
    this.settled(failure);
  }
}

/** The event with the new state can arrive a moment after the answer to the command. */
const EVENT_DELAY_MS = 150;

/**
 * A value that the user is changing. It follows the hand at once, is sent to the
 * application on the way, and returns to the saved value when that has caught up.
 */
export function useLive<T>(
  saved: T,
  send: (value: T) => Promise<unknown>,
): [value: T, change: (value: T) => void] {
  const [draft, setDraft] = useState<{ value: T } | null>(null);
  const latestSend = useRef(send);
  const queue = useRef<LatestOnly<T> | null>(null);
  useEffect(() => {
    latestSend.current = send;
  }, [send]);
  const change = useCallback((value: T) => {
    setDraft({ value });
    queue.current ??= new LatestOnly<T>(
      (v) => latestSend.current(v),
      (error) => {
        if (error !== null) {
          showError(error);
          setDraft(null);
          return;
        }
        setTimeout(() => {
          if (queue.current?.idle) setDraft(null);
        }, EVENT_DELAY_MS);
      },
    );
    queue.current.push(value);
  }, []);
  return [draft ? draft.value : saved, change];
}
