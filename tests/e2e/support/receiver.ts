/** A streaming server on this computer that writes one stream into a file. */
import assert from "node:assert/strict";
import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { FFMPEG, sleep, until } from "./app.ts";

export class Receiver {
  readonly file: string;
  private readonly process: ChildProcess;
  private readonly end: Promise<number | null>;
  private messages = "";
  private static readonly running = new Set<Receiver>();

  private constructor(file: string, process: ChildProcess) {
    this.file = file;
    this.process = process;
    this.end = new Promise((done) => process.on("close", done));
    Receiver.running.add(this);
    void this.end.then(() => Receiver.running.delete(this));
    process.stderr?.setEncoding("utf8").on("data", (text: string) => (this.messages += text));
  }

  static async start(url: string, file: string): Promise<Receiver> {
    const args = ["-hide_banner", "-v", "error", "-listen", "1", "-i", url, "-c", "copy", "-y", file];
    const receiver = new Receiver(file, spawn(FFMPEG, args, { stdio: ["ignore", "ignore", "pipe"] }));
    const port = new URL(url).port;
    // Connecting to find out would already use up the only connection.
    const waiting = new RegExp(`127\\.0\\.0\\.1:${port}\\s+0\\.0\\.0\\.0:0`);
    await until("the server", () => waiting.test(execFileSync("netstat", ["-an", "-p", "tcp"], { encoding: "utf8" })));
    return receiver;
  }

  /** Waits until the stream has ended and the file is complete. */
  async received(): Promise<string> {
    const code = await Promise.race([this.end, sleep(10_000, "still waiting", { ref: false })]);
    assert.equal(code, 0, `the server did not receive a complete stream: ${this.messages}`);
    return this.file;
  }

  /** Ends the server in the middle of a stream. */
  async fail(): Promise<void> {
    this.process.kill("SIGKILL");
    await this.end;
  }

  /** Ends the servers that a failed test has left behind. */
  static async failAll(): Promise<void> {
    await Promise.all([...Receiver.running].map((receiver) => receiver.fail()));
  }
}
