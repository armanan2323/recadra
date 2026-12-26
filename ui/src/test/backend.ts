/** Stands in for the application behind `@tauri-apps/api/core`. Only tests use it. */
import type { AppEvent } from "../bindings/AppEvent";
import type { Change } from "../bindings/Change";
import type { RecadraError } from "../bindings/RecadraError";

type Handler = (args: Record<string, unknown>) => unknown;

export interface Call {
  command: string;
  args: Record<string, unknown>;
}

class Backend {
  calls: Call[] = [];
  private handlers = new Map<string, Handler>();
  private listener: ((event: AppEvent) => void) | null = null;
  private revision = 0;

  reset(): void {
    this.calls = [];
    this.handlers.clear();
    this.listener = null;
    this.revision = 0;
  }

  /** Answers a command. Without an answer it succeeds with nothing. */
  on(command: string, handler: Handler): void {
    this.handlers.set(command, handler);
  }

  fail(command: string, error: RecadraError): void {
    this.on(command, () => Promise.reject(error as unknown as Error));
  }

  /** Arguments of all calls of one command. */
  sent(command: string): Record<string, unknown>[] {
    return this.calls.filter((c) => c.command === command).map((c) => c.args);
  }

  emit(change: Change, revision?: number): void {
    this.revision = revision ?? this.revision + 1;
    this.listener?.({ revision: this.revision, change });
  }

  listen(listener: (event: AppEvent) => void): void {
    this.listener = listener;
  }

  async call(command: string, args: Record<string, unknown>): Promise<unknown> {
    this.calls.push({ command, args });
    return await this.handlers.get(command)?.(args);
  }
}

export const backend = new Backend();

export class Channel<T> {
  readonly receive: (message: T) => void;
  constructor(receive: (message: T) => void) {
    this.receive = receive;
  }
}

export async function invoke(name: string, args: Record<string, unknown> = {}): Promise<unknown> {
  if (name === "subscribe") {
    backend.listen((args["events"] as Channel<AppEvent>).receive);
    return undefined;
  }
  if (name === "show_window") return undefined;
  return await backend.call(String(args["command"]), args["arguments"] as Record<string, unknown>);
}
