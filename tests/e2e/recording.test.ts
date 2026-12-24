/** Recording, from the button to a file that other programs can play. */
import assert from "node:assert/strict";
import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import { App, assertColor, pixel, played, playbackErrors, probe, sleep, until } from "./support/app.ts";

const RED = { color: "#c02020", size: { width: 1920, height: 1080 } };
const GREEN = { color: "#20a040", size: { width: 1920, height: 1080 } };

const phase = async (app: App) => (await app.status()).recorder.phase;
const recorded = async (app: App) => (await app.status()).recorder.recording?.output.duration_ms ?? 0;
const seconds = (path: string) => Number(probe(path).format.duration);

describe("recording", () => {
  let app: App;
  let directory: string;
  before(async () => {
    app = await App.start("recording");
    directory = await app.recordHere();
    await app.addSource("Red", "color", RED);
    // Hardware encoders are used once their test has shown that they work.
    await until("the encoder tests", async () => !(await app.snapshot()).encoders.testing, 90_000);
  });
  after(() => app.quit());

  it("records, pauses, continues and stops", async () => {
    await app.button("Record video").click();
    await app.page.locator(".topbar").getByText("Recording").waitFor();
    await until("two seconds", async () => (await recorded(app)) >= 2000);
    await app.button("Pause").click();
    await app.page.locator(".topbar").getByText("Paused").waitFor();
    const paused = await recorded(app);
    await sleep(1200);
    assert.ok((await recorded(app)) - paused < 100, "time goes on during a pause");
    await app.button("Resume").click();
    await until("one more second", async () => (await recorded(app)) >= paused + 1000);
    await app.button(/^Stop recording/).click();
    const message = await app.notice("Recording saved");
    const entry = await app.lastRecording();
    assert.ok(message.includes(entry.path.split("\\").pop() ?? "?"));
    assert.equal(entry.state, "complete");

    const { streams } = probe(entry.path);
    const video = streams.find((s) => s.codec_type === "video");
    assert.deepEqual([video?.width, video?.height, video?.avg_frame_rate], [1920, 1080, "60/1"]);
    assert.ok(streams.some((s) => s.codec_type === "audio"));
    assert.equal(playbackErrors(entry.path), "");
    assert.ok(Math.abs(seconds(entry.path) * 1000 - entry.duration_ms) < 100);
    // Without the pause.
    assert.ok(seconds(entry.path) < paused / 1000 + 2, `${seconds(entry.path)} s`);
    assertColor(pixel(entry.path, 900, 500, 1), [0xc0, 0x20, 0x20]);
  });

  it("shows changes of the scene in the recording", async () => {
    await app.call("edit", { edit: { type: "add_scene", name: "Green" } });
    const other = (await app.snapshot()).scenes.collection.scenes.find((s) => s.name === "Green");
    assert.ok(other);
    await app.call("switch_scene", { scene: other.id });
    await app.addSource("Green", "color", GREEN);
    await app.panel("Scenes").getByRole("gridcell", { name: "Scene", exact: true }).click();
    await until("the transition", async () => !(await app.status()).engine.graphics.in_transition);

    await app.button("Record video").click();
    await until("a second", async () => (await recorded(app)) >= 1200);
    await app.panel("Scenes").getByRole("gridcell", { name: "Green", exact: true }).click();
    await until("the end", async () => (await recorded(app)) >= 3000);
    await app.button(/^Stop recording/).click();
    await app.notice("Recording saved");
    const { path } = await app.lastRecording();
    assertColor(pixel(path, 900, 500, 0.5), [0xc0, 0x20, 0x20]);
    assertColor(pixel(path, 900, 500, 2.7), [0x20, 0xa0, 0x40]);
  });

  it("converts a recording to MP4 without encoding it again", async () => {
    const source = await app.lastRecording();
    await app.page.locator(".recent").getByRole("button", { name: /^More for/ }).first().click();
    await app.page.getByRole("menuitem", { name: "Convert to MP4" }).click();
    await app.notice("Converted to");
    const target = source.path.replace(/\.mkv$/, ".mp4");
    assert.ok(existsSync(source.path) && existsSync(target));
    assert.match(probe(target).format.format_name, /mp4/);
    assert.equal(
      probe(target).streams.find((s) => s.codec_type === "video")?.codec_name,
      probe(source.path).streams.find((s) => s.codec_type === "video")?.codec_name,
    );
    assert.equal(playbackErrors(target), "");
  });

  it("explains why a recording cannot start and stays usable", async () => {
    await app.recordHere({ directory: "Q:\\nowhere" });
    await app.button("Record video").click();
    const box = app.page.locator(".notice-error");
    await box.waitFor();
    assert.equal(await phase(app), "idle");
    await box.getByRole("button", { name: "Dismiss" }).click();
    await app.recordHere();
    await app.button("Record video").click();
    await until("the start", async () => (await phase(app)) === "recording");
    await app.button(/^Stop recording/).click();
    await app.notice("Recording saved");
  });

  it("completes the recording when the window is closed", async () => {
    await app.button("Record video").click();
    await until("a second", async () => (await recorded(app)) >= 1000);
    await app.desktop("close");
    const question = app.question("Close Rift Studio?");
    await question.getByText("A recording is running").waitFor();
    await question.getByRole("button", { name: "Keep it open" }).click();
    await question.waitFor({ state: "detached" });
    assert.equal(await phase(app), "recording");
    await app.desktop("close");
    await question.getByRole("button", { name: "Save and close" }).click();
    await app.ended();

    app = await App.start("recording", { keep: true });
    const entry = await app.lastRecording();
    assert.equal(entry.state, "complete");
    assert.equal(playbackErrors(entry.path), "");
  });

  it("saves the recording when Windows shuts down", async () => {
    await app.button("Record video").click();
    await until("a second", async () => (await recorded(app)) >= 1000);
    assert.equal(await app.desktop("endsession"), "agreed 1");
    // Windows ends the program after its answer.
    await app.kill();
    app = await App.start("recording", { keep: true });
    const entry = await app.lastRecording();
    assert.equal(entry.state, "complete");
    assert.equal(playbackErrors(entry.path), "");
  });

  it("finds and repairs a recording after a crash", async () => {
    await app.button("Record video").click();
    await until("three seconds", async () => (await recorded(app)) >= 3000);
    await app.kill();
    app = await App.start("recording", { keep: true });
    const notice = app.page.locator(".notice").filter({ hasText: "was interrupted" });
    await notice.waitFor();
    const entry = await app.lastRecording();
    assert.equal(entry.state, "interrupted");
    // The file can be played as it is. Only the last moments are missing.
    assert.ok(played(entry.path) > 1.5, `${played(entry.path)} s of more than 3`);

    await app.page.locator(".recent").getByRole("button", { name: /^More for/ }).first().click();
    await app.page.getByRole("menuitem", { name: "Repair" }).click();
    await app.notice("Repaired as");
    const repaired = readdirSync(directory).filter((n) => /repair/i.test(n));
    assert.equal(repaired.length, 1);
    const file = join(directory, repaired[0] ?? "");
    assert.equal(playbackErrors(file), "");
    // Now it says how long it is, so that players can jump to a position.
    assert.ok(seconds(file) > 1.5, `${seconds(file)} s`);
  });
});
