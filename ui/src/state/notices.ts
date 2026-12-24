import { create } from "zustand";
import type { Notice } from "../bindings/Notice";
import { CommandError } from "../ipc";

export interface ShownNotice extends Notice {
  id: number;
}

const MAX_SHOWN = 5;

export const useNotices = create<{ list: ShownNotice[] }>(() => ({ list: [] }));

let lastId = 0;

export function showNotice(notice: Notice): void {
  useNotices.setState(({ list }) => {
    // The same problem again replaces the old message instead of piling up.
    const others = list.filter((n) => n.message !== notice.message);
    lastId += 1;
    return { list: [...others, { ...notice, id: lastId }].slice(-MAX_SHOWN) };
  });
}

export function dismissNotice(id: number): void {
  useNotices.setState(({ list }) => ({ list: list.filter((n) => n.id !== id) }));
}

/** Message for something that went wrong. */
export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function showError(error: unknown): void {
  showNotice({
    level: "error",
    message: errorText(error),
    detail: error instanceof CommandError ? error.detail : null,
    action: null,
  });
}

/** Waits for a command and shows a message if it fails. Returns whether it worked. */
export async function attempt(work: Promise<unknown>): Promise<boolean> {
  try {
    await work;
    return true;
  } catch (error) {
    showError(error);
    return false;
  }
}
