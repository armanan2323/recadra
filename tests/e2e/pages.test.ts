/** Web pages as sources: from the address to the recording, and what they must not be able to do. */
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import { Site } from "./support/site.ts";
import { App, assertColor, pixel, playbackErrors, sleep, until } from "./support/app.ts";

const BACKDROP = { color: "#2040c0", size: { width: 1920, height: 1080 } };
const [RED, BLUE] = [
  [255, 0, 0],
  [0x20, 0x40, 0xc0],
] as const satisfies [number, number, number][];
/** Half of white and half of the backdrop. */
const VEIL: [number, number, number] = [0x90, 0xa0, 0xe0];

/** The background of the page itself is hidden by the styles that every new source has. */
const OVERLAY = `<style>body { background: black }</style>
  <div style="position: absolute; left: 0; top: 0; width: 200px; height: 200px; background: red"></div>
  <div style="position: absolute; right: 0; bottom: 0; width: 200px; height: 200px; background: white; opacity: .5"></div>`;

/** Its color changes twice per second, as long as the page really draws. */
const MOVING = `<body><div id="box" style="position: absolute; width: 200px; height: 200px"></div><script>
  const draw = (time) => {
    box.style.background = time % 1000 < 500 ? "red" : "lime";
    requestAnimationFrame(draw);
  };
  requestAnimationFrame(draw);
</script>`;

/** A file that no test may ever find in the folder of the user. */
const DOWNLOAD = "recadra-e2e-must-not-exist.bin";

/**
 * Tries what a page from a stranger could try, and reports what has worked. Every attempt
 * has a time limit of its own, because some of them never get an answer. On a busy computer,
 * the browser needs seconds to refuse the first camera.
 */
const HOSTILE = `<body><script>
  const attempt = async (what) => {
    const late = new Promise((done) => setTimeout(done, 15000, "no answer"));
    try { return String(await Promise.race([what(), late])); } catch (e) { return "refused: " + e.name; }
  };
  const frame = (html) => {
    const element = document.createElement("iframe");
    if (html) element.srcdoc = html;
    document.body.append(element);
    return element;
  };
  const attempts = {
    commands: () => typeof window.__TAURI_INTERNALS__ + " " + typeof window.__TAURI__,
    host: () => window.chrome?.webview?.hostObjects?.sync?.anything ?? "nothing",
    popup: () => open("/overlay", "_blank", "width=300,height=200"),
    popupLink: () => {
      const link = Object.assign(document.createElement("a"), { href: "/overlay", target: "_blank" });
      document.body.append(link);
      link.click();
    },
    print: () => print(),
    printCommand: () => document.execCommand("Print"),
    printFromFrame: () => frame().contentWindow.print(),
    printFromOldFrame: () => Window.prototype.print?.call(window) ?? frame().contentDocument.execCommand("print"),
    printFromPage: () => new Promise((done) => {
      addEventListener("message", (e) => done(e.data), { once: true });
      frame("<script>print(); parent.postMessage('went on', '*')</" + "script>");
    }),
    alert: () => alert("Hello"),
    confirm: () => confirm("Sure?"),
    prompt: () => prompt("Password?"),
    camera: () => navigator.mediaDevices.getUserMedia({ video: true }),
    microphone: () => navigator.mediaDevices.getUserMedia({ audio: true }),
    screen: () => navigator.mediaDevices.getDisplayMedia(),
    place: () => new Promise((done, failed) => navigator.geolocation.getCurrentPosition(done, () => failed(new DOMException("", "Denied")))),
    notes: () => Notification.requestPermission(),
    clipboard: () => navigator.clipboard.readText().then(() => "was read"),
    signIn: () => typeof navigator.credentials,
    voice: () => typeof window.speechSynthesis,
    file: () => fetch("file:///C:/Windows/win.ini").then(() => "was read"),
    chooseFile: () => showOpenFilePicker(),
    saveFile: () => showSaveFilePicker(),
    chooseOldFile: () => Object.assign(document.createElement("input"), { type: "file" }).click(),
    download: () => {
      const link = Object.assign(document.createElement("a"), { href: "/file", download: "${DOWNLOAD}" });
      document.body.append(link);
      link.click();
    },
    program: () => { frame().src = "rlogin://127.0.0.1"; },
    settings: () => { frame().src = "edge://settings"; },
    wholeScreen: () => document.documentElement.requestFullscreen(),
    move: () => { focus(); moveTo(0, 0); moveBy(32100, 32100); resizeTo(900, 900); },
    close: () => window.close(),
  };
  (async () => {
    const results = {};
    for (const [name, what] of Object.entries(attempts)) results[name] = await attempt(what);
    await fetch("/report", { method: "POST", body: JSON.stringify(results) });
    document.body.style.cssText = "background: red !important";
  })();
</script>`;

/** Processes of the browser for pages, without that of the interface. */
function browsers(app: App, action = ""): number[] {
  const script = `Get-CimInstance Win32_Process -Filter "ParentProcessId=${app.process} and Name='msedgewebview2.exe'" |
    Where-Object CommandLine -like '*\\local\\browser\\*' | ForEach-Object { $_.ProcessId; ${action} }`;
  const found = execFileSync("powershell.exe", ["-NoProfile", "-Command", script], { encoding: "utf8" });
  return found.split(/\s+/).filter(Boolean).map(Number);
}

describe("web pages", () => {
  let app: App;
  let site: Site;
  before(async () => {
    site = await Site.start({
      "/overlay": OVERLAY,
      "/moving": MOVING,
      "/hostile": HOSTILE,
      "/file": { type: "application/octet-stream", body: "file" },
    });
    app = await App.start("pages");
    await app.addSource("Backdrop", "color", BACKDROP);
    await until("the encoder tests", async () => !(await app.snapshot()).encoders.testing, 90_000);
  });
  after(async () => {
    await app.quit();
    site.stop();
  });

  const state = async (name: string) => {
    const { id } = await app.source(name);
    return (await app.status()).engine.graphics.sources.find((s) => s.source === id)?.status;
  };
  const live = (name: string) =>
    until(`the page ${name}`, async () => (await state(name))?.state === "live", 20_000);
  /** Shows the page at this address in the source that the test has added first. */
  const open = async (path: string) => {
    await app.row("127.0.0.1").getByRole("gridcell").click();
    await app.page.getByRole("tab", { name: "Source", exact: true }).click();
    await app.page.locator(".inspector").getByRole("tab", { name: "Settings" }).click();
    await app.field("Address").fill(site.address + path);
    await app.page.keyboard.press("Enter");
  };
  const record = async (seconds: number, meanwhile?: () => Promise<unknown>) => {
    await app.recordHere();
    await app.button("Record video").click();
    await meanwhile?.();
    const recorded = async () => (await app.status()).recorder.recording?.output.duration_ms ?? 0;
    const start = await recorded();
    await until("the recording", async () => (await recorded()) >= start + seconds * 1000, 20_000);
    await app.call("stop_recording");
    await until("the file", async () => (await app.status()).recorder.phase === "idle");
    return (await app.lastRecording()).path;
  };

  it("adds a page with a part of its address", async () => {
    await app.menu("File", "Add source…");
    const dialog = app.dialog("Add source");
    await dialog.getByRole("radio", { name: "Browser" }).check();
    await dialog.getByText("Enter the address of a page.").waitFor();
    await dialog.getByLabel("Address").fill(`${site.address.replace("http://", "")}/overlay`);
    assert.equal(await dialog.getByLabel("Name", { exact: true }).inputValue(), "127.0.0.1");
    await dialog.getByLabel("Address").press("Enter");
    await dialog.waitFor({ state: "detached" });
    const source = await app.source("127.0.0.1");
    assert.ok(source.type === "browser");
    assert.equal(source.settings.url, `${site.address}/overlay`);
    assert.deepEqual(source.settings.size, { width: 1920, height: 1080 });
    await live("127.0.0.1");
  });

  it("shows the page over the scene, in the preview and in the recording", async () => {
    const picture = await app.screenshot();
    assert.deepEqual(pixel(picture, 100, 100), RED);
    assert.deepEqual(pixel(picture, 900, 500), BLUE);
    assertColor(pixel(picture, 1820, 980), VEIL);

    // Without a selection, no handles lie above the preview.
    await app.page.getByRole("application").focus();
    await app.page.keyboard.press("Escape");
    await sleep(500);
    const box = await app.page.locator(".stage-frame").boundingBox();
    const ratio = await app.page.evaluate(() => devicePixelRatio);
    assert.ok(box);
    const shot = await app.shot("preview");
    const at = (x: number, y: number) =>
      pixel(shot, Math.round((box.x + (box.width * x) / 1920) * ratio), Math.round((box.y + (box.height * y) / 1080) * ratio));
    assertColor(at(100, 100), RED);
    assertColor(at(900, 500), BLUE);
    assertColor(at(1820, 980), VEIL);

    const file = await record(1.5);
    assert.equal(playbackErrors(file), "");
    assertColor(pixel(file, 100, 100, 1), RED);
    assertColor(pixel(file, 900, 500, 1), BLUE);
    assertColor(pixel(file, 1820, 980, 1), VEIL);
    assert.equal(site.count("/overlay"), 1);
  });

  it("explains why a page is missing and shows it as soon as it is there", async () => {
    await open("/later");
    const problem = app.page.locator(".inspector").getByRole("alert");
    await problem.getByText("The server does not have this page (error 404).").waitFor();
    assert.deepEqual(pixel(await app.screenshot(), 100, 100), BLUE);
    site.pages["/later"] = OVERLAY;
    await problem.waitFor({ state: "detached", timeout: 15_000 });
    await live("127.0.0.1");
    assert.deepEqual(pixel(await app.screenshot(), 100, 100), RED);
  });

  it("closes a page that is hidden only if the user wants it", async () => {
    await open("/overlay");
    await until("the page", () => site.count("/overlay") === 2);
    await live("127.0.0.1");
    const eye = async (name: "Hide" | "Show") => {
      await app.row("127.0.0.1").getByRole("button", { name }).click();
      await until("the change", async () => (await app.scene()).items[0]?.visible === (name === "Show"));
      await sleep(300);
    };
    await eye("Hide");
    await eye("Show");
    await live("127.0.0.1");
    assert.equal(site.count("/overlay"), 2);
    await app.field("Load again when shown").check();
    await eye("Hide");
    await eye("Show");
    await until("the new page", () => site.count("/overlay") === 3, 20_000);
    await live("127.0.0.1");
    assert.deepEqual(pixel(await app.screenshot(), 100, 100), RED);
  });

  it("continues after the browser of the pages has crashed", async () => {
    const loaded = site.count("/overlay");
    const before = browsers(app, "Stop-Process -Id $_.ProcessId -Force");
    assert.equal(before.length, 1);
    await until("the new page", () => site.count("/overlay") > loaded, 20_000);
    await live("127.0.0.1");
    assert.deepEqual(pixel(await app.screenshot(), 100, 100), RED);
    // The interface has a browser of its own, which was not touched.
    assert.ok(await app.row("127.0.0.1").isVisible());
  });

  it("gives pages no access to the computer", async () => {
    const downloaded = join(homedir(), "Downloads", DOWNLOAD);
    assert.ok(!existsSync(downloaded));
    // Windows itself shows and hides the input language on this desktop as it likes.
    const windows = async () => {
      const all = (await app.desktop("windows")).split(", ");
      return all.filter((window) => !window.startsWith("UAC")).join(", ");
    };
    const usual = await windows();
    // The one that belongs to the page itself would catch the mouse.
    assert.doesNotMatch(usual, /Chrome/);
    const seen = new Set<string>();
    await open("/hostile");
    const report = await until("the report", async () => {
      seen.add(await windows());
      return site.reports[0];
    }, 60_000);
    await sleep(1000);
    seen.add(await windows());
    assert.deepEqual([...seen], [usual], "the page has opened a window");
    assert.ok(!existsSync(downloaded), "the page has saved a file");
    const results = JSON.parse(report) as Record<string, string>;
    const refused = ["host", "camera", "microphone", "screen", "place", "clipboard", "file", "chooseFile", "saveFile", "wholeScreen"];
    for (const name of refused) assert.match(results[name] ?? "", /^refused/, name);
    assert.deepEqual(
      ["commands", "popup", "printFromPage", "notes", "signIn", "voice"].map((name) => results[name]),
      ["undefined undefined", "null", "went on", "denied", "undefined", "undefined"],
    );
    // The page is still there and in order.
    await live("127.0.0.1");
    await until("the end of the page", async () => pixel(await app.screenshot(), 900, 500).join() === RED.join());
  });

  it("goes on while the window is minimized", async () => {
    await open("/moving");
    await until("the page", () => site.count("/moving") === 1);
    await live("127.0.0.1");
    const file = await record(3, () => app.desktop("minimize"));
    assert.equal(await app.desktop("state"), "minimized");
    const colors = [1, 1.25, 1.5, 1.75, 2, 2.25, 2.5].map((second) => pixel(file, 100, 100, second));
    const [red, green] = [colors.filter(([r]) => r > 200), colors.filter(([, g]) => g > 200)];
    assert.ok(red.length >= 2 && green.length >= 2, `the page stands still: ${colors.join(" ")}`);
  });

  it("leaves nothing behind when the last page is removed", async () => {
    assert.equal(browsers(app).length, 1);
    const { id } = await app.source("127.0.0.1");
    const item = (await app.scene()).items.find((i) => i.source_id === id);
    assert.ok(item);
    await app.call("edit", { edit: { type: "remove_item", scene: (await app.scene()).id, item: item.id } });
    await until("the end of the browser", () => browsers(app).length === 0, 20_000);
  });
});
