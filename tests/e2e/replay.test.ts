/** The replay, from the switch and the key to files that contain what has just happened. */
import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import { App, assertColor, pixel, playbackErrors, probe, sleep, until } from "./support/app.ts";

const FULL = { width: 1920, height: 1080 };
const LENGTH = 5;

const replay = async (app: App) => (await app.status()).replay;
const seconds = (path: string) => Number(probe(path).format.duration);

describe("the replay", () => {
  let app: App;
  let directory: string;
  before(async () => {
    app = await App.start("replay");
    directory = await app.recordHere({ replay_seconds: LENGTH });
    // They would be heard by whoever works at this computer.
    await change({ replay_sounds: false });
    await app.addSource("Red", "color", { color: "#c02020", size: FULL });
    await until("the encoder tests", async () => !(await app.snapshot()).encoders.testing, 90_000);
  });
  after(() => app.quit());

  const change = async (values: object) => {
    const { settings } = await app.snapshot();
    await app.call("set_settings", { settings: { ...settings, ...values } });
  };
  const files = () => readdirSync(directory).sort();
  const toggle = () => app.page.getByRole("switch", { name: "Replay" });
  const save = () => app.button(/^Save last/);
  const state = () => app.page.locator(".topbar").getByRole("status");

  it("keeps nothing before it is switched on", async () => {
    assert.equal((await replay(app)).phase, "off");
    assert.ok(await save().isDisabled());
    await toggle().click();
    await state().getByText("Replay on").waitFor();
    await app.shot("replay-on");
    assert.deepEqual(files(), [], "nothing is written before it is saved");
  });

  it("saves what was on the screen before the button was pressed", async () => {
    await app.call("edit", { edit: { type: "add_scene", name: "Green" } });
    const other = (await app.snapshot()).scenes.collection.scenes.find((s) => s.name === "Green");
    assert.ok(other);
    // Older than what is kept, so that it must be gone afterwards.
    await until("more than its length", async () => {
      return (await replay(app)).length_ms >= LENGTH * 1000;
    });
    await app.call("switch_scene", { scene: other.id });
    await app.addSource("Green", "color", { color: "#20a040", size: FULL });
    await until("the transition", async () => !(await app.status()).engine.graphics.in_transition);
    await sleep(1500);
    await save().click();
    const message = await app.notice("Replay saved as Replay ");
    const entry = await app.lastRecording();
    assert.ok(message.includes(entry.path.split("\\").pop() ?? "?"));
    assert.deepEqual([entry.state, files().length], ["complete", 1]);

    const { streams } = probe(entry.path);
    const video = streams.find((s) => s.codec_type === "video");
    assert.deepEqual([video?.width, video?.height, video?.avg_frame_rate], [1920, 1080, "60/1"]);
    assert.ok(streams.some((s) => s.codec_type === "audio"));
    assert.equal(playbackErrors(entry.path), "");
    const length = seconds(entry.path);
    assert.ok(length > LENGTH - 0.3 && length < LENGTH + 2.5, `${length} s`);
    assertColor(pixel(entry.path, 900, 500, 0.5), [0xc0, 0x20, 0x20]);
    assertColor(pixel(entry.path, 900, 500, length - 0.5), [0x20, 0xa0, 0x40]);
    await app.page.locator(".recent").getByText(/^Replay /).waitFor();
    // It goes on, so that the same seconds can be saved again.
    assert.equal((await replay(app)).phase, "on");
  });

  it("is saved with a key while another program is in front", async () => {
    const keys = "Ctrl+Alt+Shift+F22";
    await change({ hotkeys: [{ action: { type: "save_replay" }, keys, scope: "global" }] });
    await app.panel("Recording and streaming").getByText(keys).waitFor();
    await app.desktop("hotkey", 1);
    await app.notice("Replay saved as Replay ");
    assert.equal(files().length, 2);
    await app.shot("replay-saved");
  });

  it("goes on while a recording starts and ends", async () => {
    await app.button("Record video").click();
    await state().getByText("Recording").waitFor();
    await state().getByText("Replay on").waitFor();
    // Both have encoders of their own.
    const frames = async () => {
      const { recorder, replay: kept } = await app.status();
      return [recorder.recording?.output.frames ?? 0, kept.output?.frames ?? 0] as const;
    };
    const [recorded, kept] = await frames();
    await until("pictures in both", async () => {
      const now = await frames();
      return now[0] > recorded + 30 && now[1] > kept + 30;
    });
    await app.button(/^Stop recording/).click();
    await app.notice("Recording saved");
    const recording = await app.lastRecording();
    assert.equal(playbackErrors(recording.path), "");
    assert.equal((await replay(app)).phase, "on");
  });

  it("ends without a question and forgets what was not saved", async () => {
    await toggle().click();
    await until("the end", async () => (await replay(app)).phase === "off");
    await state().getByText("Replay on").waitFor({ state: "detached" });
    assert.equal(files().length, 3);
    await toggle().click();
    await until("two seconds", async () => (await replay(app)).length_ms >= 2000);
    await save().click();
    // Closing the window at once still leaves a complete file in the list.
    await until("the file", async () => (await replay(app)).saving || files().length === 4);
    await app.desktop("close");
    await app.ended();
    app = await App.start("replay", { keep: true });
    assert.equal((await replay(app)).phase, "off", "it never starts on its own");
    const { entries } = (await app.snapshot()).library;
    assert.equal(entries.length, 4);
    assert.deepEqual(entries.map((e) => e.path).sort(), files().map((f) => join(directory, f)));
    for (const { path, state } of entries) assert.deepEqual([state, playbackErrors(path)], ["complete", ""]);
  });
});
