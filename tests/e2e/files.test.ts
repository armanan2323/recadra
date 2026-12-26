/** Everything for which Windows asks for a file. */
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import type { LevelReport } from "../../ui/src/bindings/LevelReport.ts";
import { App, FFMPEG, ROOT, assertColor, folder, pixel, until } from "./support/app.ts";

const PLUGIN = join(ROOT, "examples", "plugins", "tremolo", "plugin.json");

describe("files", () => {
  let app: App;
  let files: string;
  before(async () => {
    files = folder("files-chosen");
    const color = ["-v", "error", "-f", "lavfi", "-i", "color=0x2040c0:s=640x360"];
    execFileSync(FFMPEG, [...color, "-frames:v", "1", join(files, "Blue wall.png")]);
    app = await App.start("files");
  });
  after(() => app.quit());

  const state = async (source: string) => {
    const { sources } = (await app.status()).engine.graphics;
    const { id } = await app.source(source);
    return sources.find((s) => s.source === id)?.status.state;
  };

  it("adds a picture", async () => {
    await app.menu("File", "Add source…");
    const dialog = app.dialog("Add source");
    await dialog.getByRole("radio", { name: "Image" }).check();
    const choose = dialog.getByRole("button", { name: "Choose" });
    await choose.click();
    await app.pickFile("");
    // A cancelled window changes nothing.
    await dialog.getByText("Choose a file.").waitFor();
    await choose.click();
    await app.pickFile(join(files, "Blue wall.png"));
    // The name of the source follows the file.
    await until("the name", async () => (await dialog.getByLabel("Name", { exact: true }).inputValue()) === "Blue wall");
    await dialog.getByRole("button", { name: "Add source" }).click();
    await dialog.waitFor({ state: "detached" });
    await until("the picture", async () => (await state("Blue wall")) === "live");
    // Small pictures keep their size and appear in the middle.
    const { base } = (await app.snapshot()).profile.profile.video;
    const file = await app.screenshot();
    assertColor(pixel(file, base.width / 2, base.height / 2), [0x20, 0x40, 0xc0]);
    assertColor(pixel(file, 20, 20), [0, 0, 0]);
  });

  it("says that a file is gone and takes a new one", async () => {
    await app.quit();
    mkdirSync(join(files, "moved"));
    const moved = join(files, "moved", "Blue wall.png");
    renameSync(join(files, "Blue wall.png"), moved);
    app = await App.start("files", { keep: true });
    await until("the problem", async () => (await state("Blue wall")) === "failed");
    const row = app.row("Blue wall");
    await row.getByRole("img").waitFor();
    assert.match((await row.getByRole("img").getAttribute("aria-label")) ?? "", /not found|missing|does not exist/i);
    await row.getByRole("gridcell").dblclick();
    await app.page.locator(".inspector").getByRole("button", { name: "Change" }).click();
    await app.pickFile(moved);
    await until("the picture", async () => (await state("Blue wall")) === "live");
    await row.getByRole("img").waitFor({ state: "detached" });
  });

  it("exports scenes and imports them again", async () => {
    const file = join(files, "My scenes.json");
    await app.menu("File", "Export scenes…");
    await app.pickFile(file);
    await app.notice("Exported as My scenes.json");
    assert.ok(existsSync(file));
    await app.menu("File", "Import scenes…");
    await app.pickFile(file);
    await until("the new scenes", async () => (await app.snapshot()).collections.length === 2);
    const { scenes, collections } = await app.snapshot();
    // The imported scenes are a copy next to the current ones.
    const copy = collections.find((c) => c.id !== scenes.collection.id);
    assert.ok(copy);
    const current = { items: await app.items(), scenes: scenes.collection.scenes.length };
    await app.call("open_collection", { collection: copy.id });
    assert.deepEqual(
      { items: await app.items(), scenes: (await app.snapshot()).scenes.collection.scenes.length },
      current,
    );
  });

  it("exports a profile without the stream key", async () => {
    const key = "e2e-only-a-test-key";
    const file = join(files, "Profile.json");
    await app.call("set_stream_key", { server: "first", key });
    try {
      await app.menu("File", "Export profile…");
      await app.pickFile(file);
      await app.notice("Exported as Profile.json");
      assert.ok(!readFileSync(file, "utf8").includes(key));
    } finally {
      await app.call("delete_stream_key", { server: "first" });
    }
    await app.menu("File", "Import profile…");
    await app.pickFile(file);
    await until("the new profile", async () => (await app.snapshot()).profiles.length === 2);
  });

  it("refuses files that are something else", async () => {
    const before = await app.snapshot();
    const wrong = join(files, "Something else.json");
    writeFileSync(wrong, '{ "hello": "world" }');
    for (const entry of ["Import scenes…", "Import profile…"]) {
      await app.menu("File", entry);
      await app.pickFile(wrong);
      const box = app.page.locator(".notice-error");
      await box.waitFor();
      await box.getByRole("button", { name: "Dismiss" }).click();
    }
    const now = await app.snapshot();
    assert.deepEqual([now.collections, now.profiles], [before.collections, before.profiles]);
  });

  it("installs a plugin after it has shown what the plugin can do", async () => {
    await app.menu("Tools", "Plugins…");
    const settings = app.dialog("Settings");
    await settings.getByRole("button", { name: "Install plugin" }).click();
    await app.pickFile(PLUGIN);
    const offer = settings.getByRole("group", { name: "Install Tremolo" });
    await offer.getByText("Write messages to the log of Recadra").waitFor();
    assert.deepEqual((await app.snapshot()).plugins, []);
    await offer.getByRole("button", { name: "Install", exact: true }).click();
    const use = settings.getByRole("switch", { name: "Use Tremolo" });
    await use.waitFor();
    if (!(await use.isChecked())) await use.check();
    await settings.getByRole("button", { name: "Close" }).last().click();

    // The filter really runs in the sound of a source.
    const tone = join(files, "Tone.wav");
    execFileSync(FFMPEG, ["-v", "error", "-f", "lavfi", "-i", "sine=440:d=20", tone]);
    await app.addSource("Tone", "media", { path: tone, looping: true, restart_when_shown: false });
    await app.row("Tone").getByRole("gridcell").dblclick();
    const inspector = app.page.locator(".inspector");
    await inspector.getByRole("tab", { name: "Filters" }).click();
    await inspector.getByRole("button", { name: "Add filter" }).click();
    await app.page.getByRole("menuitem", { name: "Tremolo" }).click();
    const depth = inspector.getByRole("textbox", { name: "Depth" });
    await depth.fill("1");
    await depth.press("Enter");
    const { id } = await app.source("Tone");
    // With the full depth the sound disappears five times per second.
    const levels: number[] = [];
    await until("the changing sound", async () => {
      const report = await app.call<LevelReport>("levels");
      const tone = report.sources.find((s) => s.source === id);
      if (tone) levels.push(Math.max(...tone.channels.map((c) => c.peak)));
      return levels.length > 20 && Math.max(...levels) - Math.min(...levels) > 6;
    });
    const audio = (await app.status()).engine.audio.find((a) => a.source === id);
    assert.deepEqual(audio?.filter_problems, []);
  });

  it("saves reports without the name of the user", async () => {
    await app.menu("Tools", "Diagnostics report…");
    const dialog = app.dialog("Diagnostics");
    const file = join(files, "Report.txt");
    await dialog.getByRole("button", { name: "Save as file" }).click();
    await app.pickFile(file);
    await app.notice("Saved as Report.txt");
    const log = join(files, "Log.txt");
    await dialog.getByRole("tab", { name: "Log" }).click();
    await dialog.getByRole("button", { name: "Save as file" }).click();
    await app.pickFile(log);
    await app.notice("Saved as Log.txt");
    await app.page.keyboard.press("Escape");
    for (const path of [file, log]) {
      const text = readFileSync(path, "utf8");
      assert.match(text, /Recadra|recadra/);
      assert.ok(!text.toLowerCase().includes(homedir().toLowerCase()), `${path} names the user folder`);
    }
    assert.match(readFileSync(file, "utf8"), /Graphics cards[\s\S]*Encoders/);
  });
});
