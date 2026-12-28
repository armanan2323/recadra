/** Starts the real program with data of its own and drives its user interface. */
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { type AddressInfo, createServer } from "node:net";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { type Browser, type Locator, type Page, chromium } from "playwright-core";
import type { AppStatus } from "../../../ui/src/bindings/AppStatus.ts";
import type { Language } from "../../../ui/src/bindings/Language.ts";
import type { RecordingEntry } from "../../../ui/src/bindings/RecordingEntry.ts";
import type { Scene } from "../../../ui/src/bindings/Scene.ts";
import type { Snapshot } from "../../../ui/src/bindings/Snapshot.ts";
import type { Source } from "../../../ui/src/bindings/Source.ts";
import { RUSSIAN } from "../../../ui/src/texts/russian.ts";

export { sleep };

export const ROOT = resolve(import.meta.dirname, "../../..");
/** Everything that the tests write. */
const OUTPUT = join(ROOT, "test-output", "e2e");
const PROGRAM = process.env["RECADRA_E2E_PROGRAM"] ?? join(ROOT, "target", "debug", "recadra.exe");
const TOOLS = join(ROOT, "third_party", "ffmpeg", "bin");
export const FFMPEG = join(TOOLS, "ffmpeg.exe");
const DESKTOP = join(import.meta.dirname, "desktop.ps1");

/** Waits until something is there or true. */
export async function until<T>(
  what: string,
  get: () => T | Promise<T>,
  timeout = 10_000,
): Promise<NonNullable<T>> {
  const end = Date.now() + timeout;
  for (;;) {
    const value = await get();
    if (value) return value;
    assert.ok(Date.now() < end, `timed out: ${what}`);
    await sleep(50);
  }
}

export async function freePort(): Promise<number> {
  const server = createServer();
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const { port } = server.address() as AddressInfo;
  await new Promise((done) => server.close(done));
  return port;
}

/** An empty folder for the files of a test. */
export function folder(name: string): string {
  const path = join(OUTPUT, name);
  rmSync(path, { recursive: true, force: true });
  mkdirSync(path, { recursive: true });
  return path;
}

export interface Options {
  /** Keeps the data of the last start with this name. */
  keep?: boolean;
  /** Answers the questions of the first start with an empty scene. */
  welcome?: boolean;
  /** English on every computer, unless a test is about the other one. */
  language?: Language;
}

/** A started program on the desktop for tests. */
interface Running {
  id: number;
  /** The code with which it ends. */
  exit: Promise<number>;
  /** Does something that only Windows can do. `desktop.ps1` describes all actions. */
  ask: (action: string, ...values: (string | number)[]) => Promise<string>;
}

export class App {
  page: Page;
  readonly data: string;
  readonly process: number;
  /** Errors of the page, which no test may cause. */
  readonly errors: string[] = [];
  /** Does something with the window that only Windows can do. */
  readonly desktop: Running["ask"];
  /** Of the texts that the functions here look for. */
  language: Language;
  private readonly port: number;
  private readonly exit: Promise<number>;

  private constructor(
    page: Page,
    data: string,
    port: number,
    { id, exit, ask }: Running,
    language: Language,
  ) {
    this.page = page;
    this.language = language;
    this.data = data;
    this.port = port;
    this.process = id;
    this.exit = exit;
    this.desktop = ask;
    this.watch();
  }

  private watch(): void {
    this.page.setDefaultTimeout(8000);
    this.page.on("pageerror", (e) => this.errors.push(e.message));
    this.page.on("console", (m) => {
      if (m.type() === "error") this.errors.push(m.text());
    });
  }

  private async disconnect(): Promise<void> {
    await this.page.context().browser()?.close().catch(() => undefined);
  }

  /** Waits for the page and until it can be used. */
  private static async connect(port: number): Promise<Page> {
    let browser: Browser | undefined;
    const page = await until(
      "the window",
      async () => {
        browser ??= await chromium
          .connectOverCDP(`http://127.0.0.1:${port}`, { timeout: 2000 })
          .catch(() => undefined);
        return browser?.contexts()[0]?.pages()[0];
      },
      30_000,
    );
    await page.locator(".statusbar").waitFor();
    // The page gets no keys before the window is visible.
    await page.evaluate(() => {
      const seen = () => (document.documentElement.dataset["keys"] = "seen");
      window.addEventListener("keydown", seen, { capture: true, once: true });
    });
    await until("the keyboard", async () => {
      await page.keyboard.press("Shift");
      return page.evaluate(() => "keys" in document.documentElement.dataset);
    });
    return page;
  }

  static async start(
    name: string,
    { keep = false, welcome = true, language = "en" }: Options = {},
  ): Promise<App> {
    assert.ok(existsSync(PROGRAM), `${PROGRAM} is missing. scripts/check.ps1 builds it.`);
    const data = join(OUTPUT, name, "data");
    if (!keep) folder(name);
    const settings = join(data, "config", "settings.json");
    if (!existsSync(settings)) {
      mkdirSync(join(data, "config"), { recursive: true });
      const document = { format: "recadra/settings", version: 1, data: { language } };
      writeFileSync(settings, JSON.stringify(document));
    }
    const port = await freePort();
    const running = await App.launch(data, port);
    const app = new App(await App.connect(port), data, port, running, language);
    if (welcome && !(await app.snapshot()).settings.setup_finished) {
      await app.button(app.say("Start with an empty scene")).click();
      await app.page.getByRole("dialog").waitFor({ state: "detached" });
    }
    return app;
  }

  /** A text of the program in the language that it has now. */
  say = (english: keyof typeof RUSSIAN): string =>
    this.language === "ru" ? RUSSIAN[english] : english.replace(/\|.*$/, "");

  /** Continues with the page that has replaced a crashed one. */
  async reconnect(): Promise<void> {
    await this.disconnect();
    this.page = await App.connect(this.port);
    this.watch();
  }

  /** Only starts the program, without waiting for its window. */
  static async launch(data: string, port: number): Promise<Running> {
    const options = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", DESKTOP];
    const shell = spawn("powershell.exe", [...options, "-Program", PROGRAM, "-Cache", OUTPUT], {
      env: {
        ...process.env,
        RECADRA_DATA_DIR: data,
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
      },
      stdio: ["pipe", "pipe", "inherit"],
    });
    const waiting: ((line: string) => void)[] = [];
    let code = -1;
    let id = 0;
    createInterface(shell.stdout).on("line", (line) => {
      const [word, rest = ""] = line.split(/ (.*)/, 2);
      if (word === "started") id = Number(rest);
      else if (word === "exit") code = Number(rest);
      else waiting.shift()?.(line);
    });
    const exit = new Promise<number>((done) => {
      shell.on("close", () => {
        waiting.splice(0).forEach((answer) => answer("failed The program has ended."));
        done(code);
      });
    });
    const ask: Running["ask"] = async (action, ...values) => {
      const answer = await new Promise<string>((done) => {
        waiting.push(done);
        shell.stdin.write(`${[action, ...values].join("|")}\n`);
      });
      assert.ok(answer.startsWith("ok "), `${action}: ${answer}`);
      return answer.slice(3);
    };
    await until("the program", () => id, 20_000);
    return { id, exit, ask };
  }

  // Commands, for preparing and checking. Tests use the interface for what they are about.

  async call<T = unknown>(command: string, args: object = {}): Promise<T> {
    return this.page.evaluate(
      ([name, values]) => {
        const { __TAURI_INTERNALS__: tauri } = window as unknown as {
          __TAURI_INTERNALS__: { invoke: (name: string, args: object) => Promise<unknown> };
        };
        return tauri.invoke("call", { command: name, arguments: values });
      },
      [command, args] as const,
    ) as Promise<T>;
  }

  snapshot = (): Promise<Snapshot> => this.call("snapshot");
  status = (): Promise<AppStatus> => this.call("status");

  async scene(): Promise<Scene> {
    const { collection } = (await this.snapshot()).scenes;
    const scene = collection.scenes.find((s) => s.id === collection.current_scene);
    assert.ok(scene);
    return scene;
  }

  async source(name: string): Promise<Source> {
    const { sources } = (await this.snapshot()).scenes.collection;
    const source = sources.find((s) => s.name === name);
    assert.ok(source, `there is no source ${name}`);
    return source;
  }

  /** Names of the sources of the current scene from front to back. */
  async items(): Promise<string[]> {
    const { sources } = (await this.snapshot()).scenes.collection;
    return (await this.scene()).items.map((i) => sources.find((s) => s.id === i.source_id)?.name ?? "");
  }

  /** Adds a source without the window for it. */
  async addSource(name: string, type: string, settings: object): Promise<void> {
    const scene = (await this.scene()).id;
    await this.call("edit", { edit: { type: "add_source", scene, name, kind: { type, settings } } });
  }

  /** Lets recordings go into the folder of this test, and returns it. */
  async recordHere(change: object = {}): Promise<string> {
    const directory = join(this.data, "..", "recordings");
    mkdirSync(directory, { recursive: true });
    const { profile } = (await this.snapshot()).profile;
    const recording = { ...profile.recording, directory, ...change };
    await this.call("set_profile", { profile: { ...profile, recording } });
    return directory;
  }

  // The interface

  button = (name: string | RegExp, options: { exact?: boolean } = {}): Locator =>
    this.page.getByRole("button", { name, ...options });
  dialog = (name: string | RegExp): Locator => this.page.getByRole("dialog", { name });
  question = (name: string | RegExp): Locator => this.page.getByRole("alertdialog", { name });
  panel = (name: string): Locator => this.page.getByRole("region", { name, exact: true });
  row = (name: string): Locator => this.page.getByRole("row").filter({ hasText: name });
  field = (label: string | RegExp): Locator => this.page.getByLabel(label, { exact: typeof label === "string" });

  /** Opens a menu of the menu bar and chooses an entry, through submenus if necessary. */
  async menu(name: string, ...entries: string[]): Promise<void> {
    await this.page.getByRole("menubar").getByRole("menuitem", { name, exact: true }).click();
    await this.choose(...entries);
  }

  /** Chooses an entry of the menu that is open. */
  async choose(...entries: string[]): Promise<void> {
    for (const entry of entries) {
      // Entries that can be selected have roles of their own.
      const all = this.page.getByRole("menu").last().locator("[role^=menuitem]");
      await all.filter({ hasText: entry }).click();
    }
  }

  /** Waits for a message and closes it, so that a later one can be told apart. */
  async notice(text: string | RegExp, timeout = 15_000): Promise<string> {
    const box = this.page.locator(".notice").filter({ hasText: text }).last();
    await box.waitFor({ timeout });
    const message = await box.locator("p").first().innerText();
    await box.getByRole("button", { name: this.say("Dismiss") }).click();
    return message;
  }

  /** Answers a file window of Windows. Without a path, the window is cancelled. */
  pickFile = (path: string): Promise<string> => this.desktop("pick", path);

  /** Changes the size of the window and returns the size that its content really gets. */
  async resize(width: number, height: number): Promise<string> {
    await this.desktop("resize", width, height);
    const size = await this.desktop("state");
    await until("the size of the page", () =>
      this.page.evaluate(
        (wanted) =>
          `${Math.round(innerWidth * devicePixelRatio)}x${Math.round(innerHeight * devicePixelRatio)}` === wanted,
        size,
      ),
    );
    return size;
  }

  /** A picture of the window with the preview, which screenshots of the page do not contain. */
  async shot(name: string): Promise<string> {
    const path = join(this.data, "..", `${name}.png`);
    await this.desktop("shot", path);
    return path;
  }

  /** The recording that was completed last. */
  async lastRecording(): Promise<RecordingEntry> {
    const entry = (await this.snapshot()).library.entries[0];
    assert.ok(entry);
    return entry;
  }

  /** Saves the picture of the canvas with the button for it and returns the file. */
  async screenshot(): Promise<string> {
    const directory = await this.recordHere();
    await this.button("Take a screenshot").click();
    const message = await this.notice("Screenshot saved");
    const name = /saved as (.+\.png)/.exec(message)?.[1];
    assert.ok(name, message);
    return join(directory, name);
  }

  // The end

  /** Waits until the program has ended by itself. */
  async ended(): Promise<void> {
    // Without a reference, so that this timer does not hold up the end of the tests.
    const code = await Promise.race([this.exit, sleep(20_000, "still running", { ref: false })]);
    await this.disconnect();
    assert.equal(code, 0, "the program did not end in the regular way");
  }

  async quit(): Promise<void> {
    // The page disappears before it can receive an answer.
    void this.call("quit").catch(() => undefined);
    await this.ended();
    assert.deepEqual(this.errors, [], "the page reported errors");
  }

  /** Ends the program like a crash or a power failure. */
  async kill(): Promise<void> {
    process.kill(this.process, "SIGKILL");
    await this.exit;
    await this.disconnect();
  }
}

// Files

export interface Probe {
  format: { duration: string; format_name: string };
  streams: {
    codec_type: string;
    codec_name: string;
    width?: number;
    height?: number;
    avg_frame_rate: string;
    tags?: Record<string, string>;
  }[];
}

/** What a file contains. Fails if it cannot be read. */
export function probe(path: string): Probe {
  const args = ["-v", "error", "-show_streams", "-show_format", "-of", "json", path];
  return JSON.parse(execFileSync(join(TOOLS, "ffprobe.exe"), args, { encoding: "utf8" })) as Probe;
}

/** Time of the last keyframe at or before a moment, in seconds. */
export function keyframeBefore(path: string, seconds: number): number {
  const shown = ["-select_streams", "v:0", "-show_entries", "packet=pts_time,flags", "-of", "json"];
  const output = execFileSync(join(TOOLS, "ffprobe.exe"), ["-v", "error", ...shown, path], { encoding: "utf8" });
  const { packets } = JSON.parse(output) as { packets: { pts_time: string; flags: string }[] };
  const times = packets.filter((p) => p.flags.startsWith("K")).map((p) => Number(p.pts_time));
  return Math.max(...times.filter((time) => time <= seconds));
}

/** Plays a whole file and returns what is wrong with it. */
export function playbackErrors(path: string): string {
  const args = ["-hide_banner", "-v", "error", "-i", path, "-f", "null", "-"];
  const { stderr, status } = spawnSync(FFMPEG, args, { encoding: "utf8" });
  return status === 0 ? stderr.trim() : `FFmpeg failed: ${stderr}`;
}

/** Seconds that can be played, also when the file itself does not say how long it is. */
export function played(path: string): number {
  const args = ["-v", "error", "-i", path, "-f", "null", "-progress", "pipe:1", "-"];
  const { stdout } = spawnSync(FFMPEG, args, { encoding: "utf8" });
  return Number([...stdout.matchAll(/out_time_us=(\d+)/g)].at(-1)?.[1] ?? 0) / 1e6;
}

/** Color of a pixel in a picture, or in a video after some seconds. */
export function pixel(path: string, x: number, y: number, seconds = 0): [number, number, number] {
  const args = ["-v", "error", ...(seconds ? ["-ss", String(seconds)] : []), "-i", path];
  // Two pixels in both directions, because videos store colors at half the resolution.
  args.push("-frames:v", "1", "-vf", `crop=2:2:${x}:${y}`, "-f", "rawvideo", "-pix_fmt", "rgb24", "-");
  const [r = -1, g = -1, b = -1] = execFileSync(FFMPEG, args);
  return [r, g, b];
}

/** Colors change a little when a video is encoded. */
export function assertColor(actual: [number, number, number], expected: [number, number, number]): void {
  const far = actual.some((v, i) => Math.abs(v - (expected[i] ?? 0)) > 8);
  assert.ok(!far, `the color is ${actual.join()} instead of ${expected.join()}`);
}
