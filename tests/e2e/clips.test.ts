/** Clips of recordings, from the player in the window to the new files. */
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync, readdirSync, renameSync } from "node:fs";
import { basename, join } from "node:path";
import { after, before, describe, it } from "node:test";
import type { RecordingEntry } from "../../ui/src/bindings/RecordingEntry.ts";
import { TRANSFORM_DEFAULTS } from "../../ui/src/bindings/defaults.ts";
import { App, FFMPEG, assertColor, keyframeBefore, pixel, playbackErrors, probe, sleep, until } from "./support/app.ts";

const RED: [number, number, number] = [0xc0, 0x20, 0x20];
const GREEN: [number, number, number] = [0x20, 0xa0, 0x40];

describe("clips", () => {
  let app: App;
  let directory: string;
  let recording: RecordingEntry;
  let hash: string;
  const hashOf = (path: string) => createHash("sha256").update(readFileSync(path)).digest("hex");
  const dialog = () => app.dialog("Create a clip");
  const slider = (name: string) => dialog().getByRole("slider", { name });
  /** A file in the list of recordings, and not its clips. */
  const listed = (path: string) => {
    const name = app.page.getByText(basename(path), { exact: true });
    return app.dialog("Recordings").getByRole("listitem").filter({ has: name });
  };
  const original = () => listed(recording.path);

  before(async () => {
    app = await App.start("clips");
    directory = await app.recordHere();
    // The left third is red, everything else is green.
    await app.addSource("Green", "color", { color: "#20a040", size: { width: 1920, height: 1080 } });
    await app.addSource("Red", "color", { color: "#c02020", size: { width: 640, height: 1080 } });
    // New sources fill the canvas.
    const { id: scene, items } = await app.scene();
    const edit = { type: "set_transform", scene, item: items[0]?.id, transform: TRANSFORM_DEFAULTS };
    await app.call("edit", { edit });
    await until("the encoder tests", async () => !(await app.snapshot()).encoders.testing, 90_000);
    await sleep(300);
    await app.button("Record video").click();
    await until("four seconds", async () => {
      return ((await app.status()).recorder.recording?.output.duration_ms ?? 0) > 4000;
    });
    await app.button(/^Stop recording/).click();
    await app.notice("Recording saved");
    recording = await app.lastRecording();
    hash = hashOf(recording.path);
  });
  after(() => app.quit());

  /** Chooses a part, creates the clip and returns its file. */
  const create = async (start: string, end: string) => {
    for (const [name, time] of [["Start", start], ["End", end]] as const) {
      await dialog().getByRole("textbox", { name, exact: true }).fill(time);
      await app.page.keyboard.press("Enter");
    }
    await app.button("Create clip").click();
    await dialog().waitFor({ state: "detached" });
    const name = /saved as (.+)\.$/.exec(await app.notice("Clip saved as ", 60_000))?.[1];
    assert.ok(name);
    const entry = await app.lastRecording();
    assert.equal(entry.path, join(directory, name));
    assert.deepEqual([entry.state, playbackErrors(entry.path)], ["complete", ""]);
    return entry;
  };
  const check = (entry: RecordingEntry, width: number, height: number, seconds: number, extra = 0.05) => {
    const { streams, format } = probe(entry.path);
    const video = streams.find((s) => s.codec_type === "video");
    assert.deepEqual([video?.codec_name, video?.width, video?.height], ["h264", width, height]);
    assert.equal(video?.avg_frame_rate, "60/1");
    assert.deepEqual(entry.video.size, { width, height });
    assert.ok(streams.some((s) => s.codec_type === "audio"));
    assert.ok(Math.abs(Number(format.duration) - seconds) < extra, `${format.duration} s instead of ${seconds} s`);
  };

  it("play the recording in the window", async () => {
    await app.panel("Recent recordings").getByRole("button", { name: /^More for / }).click();
    await app.choose("Create a clip…");
    await dialog().getByRole("button", { name: "Play" }).waitFor();
    const video = dialog().getByLabel("Recording", { exact: true });
    await until("the first picture", () =>
      video.evaluate((v) => (v as HTMLVideoElement).readyState >= HTMLMediaElement.HAVE_FUTURE_DATA),
    );
    const size = await video.evaluate((v) => [
      (v as HTMLVideoElement).videoWidth,
      (v as HTMLVideoElement).videoHeight,
    ]);
    assert.deepEqual(size, [1920, 1080]);
    // Slowly, because a busy computer would reach the end before the click on "Pause".
    await video.evaluate((v) => void ((v as HTMLVideoElement).playbackRate = 0.25));
    await dialog().getByRole("button", { name: "Play" }).click();
    const position = async () => Number(await slider("Position").getAttribute("aria-valuenow"));
    await until("a quarter of a second", async () => (await position()) > 250);
    await dialog().getByRole("button", { name: "Pause" }).click();
    // Any place can be reached, not only what was already loaded.
    const line = await dialog().locator(".clip-line").boundingBox();
    assert.ok(line);
    await app.page.mouse.click(line.x + line.width * 0.75, line.y + line.height / 2);
    assert.ok(Math.abs((await position()) - recording.duration_ms * 0.75) < 100);
    await until("the picture there", () =>
      video.evaluate((v) => !(v as HTMLVideoElement).seeking && (v as HTMLVideoElement).currentTime > 2.5),
    );
    // A player that is interrupted while it reads the index of a long file loses it. It then
    // reads everything up to the place. So every search has to end before the next one.
    await video.evaluate((v) => {
      let seeks = "";
      const note = (sign: string) => (v.dataset["seeks"] = seeks += sign);
      v.addEventListener("seeking", () => note("<"));
      // The end of the search before may be reported only now.
      v.addEventListener("seeked", () => seeks && note(">"));
    });
    await app.page.mouse.down();
    await app.page.mouse.move(line.x + line.width * 0.3, line.y + line.height / 2, { steps: 25 });
    await app.page.mouse.up();
    const end = (await position()) / 1000;
    assert.ok(Math.abs(end * 1000 - recording.duration_ms * 0.3) < 100);
    await until("the last place", () =>
      video.evaluate((v, at) => {
        const { seeking, currentTime } = v as HTMLVideoElement;
        return !seeking && Math.abs(currentTime - at) < 0.01;
      }, end),
    );
    const seeks = async () => (await video.getAttribute("data-seeks")) ?? "";
    await until("the report about it", async () => (await seeks()).endsWith(">"));
    assert.match(await seeks(), /^(<>)+$/);
    // The pictures of the timeline come from the program as well.
    await until("the pictures", () =>
      dialog()
        .locator(".clip-strip img")
        .evaluateAll((all) => all.length > 5 && all.every((i) => (i as HTMLImageElement).naturalWidth > 0)),
    );
    await app.shot("clip-recorded");
  });

  it("show the part of the picture that was dragged into the frame", async () => {
    await dialog().getByRole("radio", { name: "Vertical" }).click();
    const frame = await slider("Part of the picture").boundingBox();
    assert.ok(frame);
    await app.page.mouse.move(frame.x + 20, frame.y + 50);
    await app.page.mouse.down();
    await app.page.mouse.move(frame.x - 600, frame.y + 50, { steps: 5 });
    await app.page.mouse.up();
    assert.equal(await slider("Part of the picture").getAttribute("aria-valuenow"), "0");
    await app.shot("clip-part");
    const entry = await create("0:00.50", "0:02.50");
    assert.ok(entry.path.endsWith(" (vertical).mp4"));
    check(entry, 1080, 1920, 2);
    for (const [x, y] of [[20, 20], [1050, 1900]] as const) assertColor(pixel(entry.path, x, y, 1), RED);
  });

  it("can show the whole picture in front of a blurred one", async () => {
    await app.button("All recordings").click();
    await original().getByRole("button", { name: "Create a clip" }).click();
    await dialog().getByRole("radio", { name: "Vertical" }).click();
    await dialog().getByRole("radio", { name: "Show all" }).click();
    await app.shot("clip-whole");
    const entry = await create("1", "2");
    assert.ok(entry.path.endsWith(" (vertical) (2).mp4"), entry.path);
    check(entry, 1080, 1920, 1);
    assertColor(pixel(entry.path, 100, 960, 0.5), RED);
    assertColor(pixel(entry.path, 900, 960, 0.5), GREEN);
    // The background is the middle of the picture, and darker.
    const [r, g, b] = pixel(entry.path, 900, 100, 0.5);
    assert.ok(g > 60 && g < 130 && r < 60 && b < 80, `${r} ${g} ${b}`);
  });

  it("are copied without encoding them again", async () => {
    await original().getByRole("button", { name: "Create a clip" }).click();
    await dialog().getByRole("switch", { name: "Copy without encoding again" }).click();
    const entry = await create("2.5", "4");
    assert.ok(entry.path.endsWith(" (clip).mkv"));
    // It begins with the last keyframe before the start. That is the one after two seconds, or a
    // little later if the computer was too slow for some pictures. Whole packets make it longer.
    check(entry, 1920, 1080, 4 - keyframeBefore(recording.path, 2.5), 0.1);
    assertColor(pixel(entry.path, 100, 500, 1), RED);
    assertColor(pixel(entry.path, 1500, 500, 1), GREEN);
    await app.page.keyboard.press("Escape");
  });

  it("show single pictures of formats that the window cannot play", async () => {
    // Nobody records like this, but the window meets the same problem with some codecs. The
    // copy was not opened yet, so nothing of it is still in the memory of the window.
    const { path } = await app.lastRecording();
    assert.ok(path.endsWith(" (clip).mkv"));
    const other = join(directory, "other.mkv");
    execFileSync(FFMPEG, ["-v", "error", "-i", path, "-c:v", "mpeg2video", "-q:v", "3", other]);
    renameSync(other, path);
    await app.button("All recordings").click();
    await listed(path).getByRole("button", { name: "Create a clip" }).click();
    await dialog().getByText("This window cannot play the format").waitFor();
    const picture = dialog().getByRole("img", { name: "Picture of the recording" });
    await until("a picture", () => picture.evaluate((i) => (i as HTMLImageElement).naturalWidth === 1280));
    await app.shot("clip-pictures");
    check(await create("0.5", "1.5"), 1920, 1080, 1);
    await app.page.keyboard.press("Escape");
  });

  it("leave the recording as it was", async () => {
    assert.equal(hashOf(recording.path), hash);
    // Nothing incomplete is left behind.
    const { entries } = (await app.snapshot()).library;
    assert.deepEqual(readdirSync(directory).length, entries.length);
    assert.equal(entries.length, 5);
  });
});
