import { Channel, invoke } from "@tauri-apps/api/core";
import type { AppEvent } from "./bindings/AppEvent";
import type { ErrorKind } from "./bindings/ErrorKind";
import type { RiftError } from "./bindings/RiftError";

/** A command failed. The message is written for the user. */
export class CommandError extends Error {
  readonly kind: ErrorKind;
  readonly detail: string | null;

  constructor(error: RiftError) {
    super(error.message);
    this.name = "CommandError";
    this.kind = error.kind;
    this.detail = error.detail ?? null;
  }
}

function isRiftError(value: unknown): value is RiftError {
  return typeof value === "object" && value !== null && "message" in value && "kind" in value;
}

/** Runs a command of the application. The typed functions are in `bindings/commands.ts`. */
export async function call<T>(command: string, args: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>("call", { command, arguments: args });
  } catch (error) {
    if (isRiftError(error)) throw new CommandError(error);
    throw new CommandError({
      kind: "internal",
      message: "Rift Studio did not respond.",
      detail: `${command}: ${String(error)}`,
    });
  }
}

/** Receives everything that changes in the application from now on. */
export async function subscribe(receive: (event: AppEvent) => void): Promise<void> {
  await invoke("subscribe", { events: new Channel<AppEvent>(receive) });
}

/** The window stays hidden until its first content is visible. */
export async function showWindow(): Promise<void> {
  await invoke("show_window");
}
