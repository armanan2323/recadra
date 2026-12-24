/** The first start, scenes, sources and how they are kept. */
import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { App, assertColor, pixel, until } from "./support/app.ts";

describe("scenes and sources", () => {
  let app: App;
  before(async () => {
    app = await App.start("scenes", { welcome: false });
  });
  after(() => app.quit());

  it("welcomes new users and asks before anything is captured", async () => {
    const welcome = app.dialog("Welcome to Rift Studio");
    await welcome.waitFor();
    assert.deepEqual(await app.items(), []);
    await app.button("Start with an empty scene").click();
    await welcome.waitFor({ state: "detached" });
    assert.deepEqual(await app.items(), []);
    assert.equal((await app.snapshot()).settings.setup_finished, true);
    await app.page.getByText("This scene is empty.").waitFor();
  });

  it("adds sources with their settings", async () => {
    await app.panel("Sources").getByRole("button", { name: "Add source" }).first().click();
    const dialog = app.dialog("Add source");
    await dialog.getByRole("radio", { name: "Color" }).check();
    await dialog.getByLabel("Color as a hexadecimal number").fill("#2040c0");
    await dialog.getByLabel("Name", { exact: true }).fill("Backdrop");
    await dialog.getByRole("button", { name: "Add source" }).click();
    await dialog.waitFor({ state: "detached" });

    await app.menu("File", "Add source…");
    await dialog.getByRole("radio", { name: "Text" }).check();
    await dialog.getByLabel("Text", { exact: true }).last().fill("Hello");
    await dialog.getByRole("button", { name: "Add source" }).click();
    await dialog.waitFor({ state: "detached" });
    // New sources are in front of the others.
    assert.deepEqual(await app.items(), ["Text", "Backdrop"]);
    const text = await app.source("Text");
    assert.ok(text.type === "text" && text.settings.text === "Hello");
  });

  it("explains what is missing before a source can be added", async () => {
    await app.menu("File", "Add source…");
    const dialog = app.dialog("Add source");
    await dialog.getByRole("radio", { name: "Image" }).check();
    assert.ok(await dialog.getByRole("button", { name: "Add source" }).isDisabled());
    await dialog.getByText("Choose a file.").waitFor();
    await app.page.keyboard.press("Escape");
    await dialog.waitFor({ state: "detached" });
  });

  it("changes the order, the name, the visibility and the lock", async () => {
    const list = app.panel("Sources");
    await app.row("Backdrop").getByRole("gridcell").click();
    await app.page.keyboard.press("Alt+ArrowUp");
    await until("the new order", async () => (await app.items()).join() === "Backdrop,Text");
    await app.page.keyboard.press("Alt+ArrowDown");
    await until("the old order", async () => (await app.items()).join() === "Text,Backdrop");

    await app.page.keyboard.press("F2");
    await app.field("Name of the source").fill("Wall");
    await app.page.keyboard.press("Enter");
    await app.row("Wall").waitFor();

    await app.row("Wall").getByRole("button", { name: "Hide" }).click();
    await app.row("Wall").getByRole("button", { name: "Show" }).click();
    await app.row("Wall").getByRole("button", { name: "Lock position" }).click();
    await list.getByRole("button", { name: "Unlock position" }).click();
    const wall = (await app.scene()).items[1];
    assert.ok(wall?.visible && !wall.locked);
  });

  it("moves entries with the pointer", async () => {
    const from = await app.row("Wall").boundingBox();
    const to = await app.row("Text").boundingBox();
    assert.ok(from && to);
    const { mouse } = app.page;
    await mouse.move(from.x + 60, from.y + from.height / 2);
    await mouse.down();
    await mouse.move(from.x + 60, from.y, { steps: 4 });
    await mouse.move(to.x + 60, to.y + 3, { steps: 4 });
    await mouse.up();
    await until("the new order", async () => (await app.items()).join() === "Wall,Text");
    await app.page.keyboard.press("Control+z");
    await until("the old order", async () => (await app.items()).join() === "Text,Wall");
  });

  it("moves, resizes and crops in the preview", async () => {
    const { video } = (await app.snapshot()).profile.profile;
    await app.row("Wall").getByRole("gridcell").click();
    const frame = await app.page.locator(".stage-frame").boundingBox();
    assert.ok(frame);
    const scale = (frame.width - 3) / video.base.width;
    const at = (x: number, y: number) => [frame.x + 1.5 + x * scale, frame.y + 1.5 + y * scale] as const;
    const drag = async (from: readonly [number, number], to: readonly [number, number], key?: string) => {
      if (key) await app.page.keyboard.down(key);
      await app.page.mouse.move(...from);
      await app.page.mouse.down();
      await app.page.mouse.move(...at(500, 500), { steps: 3 });
      await app.page.mouse.move(...to, { steps: 5 });
      await app.page.mouse.up();
      if (key) await app.page.keyboard.up(key);
    };
    const transform = async () => (await app.scene()).items[1]?.transform;
    const near = (a: number | undefined, b: number) => a !== undefined && Math.abs(a - b) <= 2 / scale;

    // The lower right corner goes to the middle, with the proportions of the picture.
    const { width, height } = video.base;
    await drag(at(width, height), at(width / 2, height / 2));
    // Colors fill a box, whose size changes.
    const size = async () => (await transform())?.bounds?.size;
    await until("the new size", async () => near((await size())?.x, width / 2));
    assert.ok(near((await size())?.y, height / 2));

    // The whole source to the right. It stops exactly at the middle.
    await drag(at(300, 200), at(300 + width / 2 - 6, 200 + 3));
    await until("the new position", async () => (await transform())?.position.x === width / 2);
    assert.equal((await transform())?.position.y, 0);

    // The left edge with Alt cuts off a part.
    await drag(at(width / 2, height / 4), at(width / 2 + 200, height / 4), "Alt");
    await until("the crop", async () => ((await transform())?.crop.left ?? 0) > 0);

    const file = await app.screenshot();
    assertColor(pixel(file, width / 2 + 100, 100), [0, 0, 0]);
    assertColor(pixel(file, width / 2 + 300, 100), [0x20, 0x40, 0xc0]);
    assertColor(pixel(file, width / 2 - 300, 100), [0, 0, 0]);
    for (let i = 0; i < 3; i++) await app.page.keyboard.press("Control+z");
    await until("the start", async () => (await size())?.x === width);
  });

  it("edits the position as numbers and with the keyboard", async () => {
    await app.row("Text").getByRole("gridcell").dblclick();
    const inspector = app.page.locator(".inspector");
    await inspector.getByRole("tab", { name: "Position" }).click();
    const position = async () => (await app.scene()).items[0]?.transform.position;
    const x = inspector.getByRole("textbox", { name: "Horizontal position" });
    await x.fill("120");
    await x.press("Enter");
    await until("the position", async () => (await position())?.x === 120);
    await app.page.getByRole("application").focus();
    await app.page.keyboard.press("Shift+ArrowRight");
    await app.page.keyboard.press("ArrowLeft");
    await until("the steps", async () => (await position())?.x === 129);
    await x.fill("far");
    assert.equal(await x.getAttribute("aria-invalid"), "true");
    await x.press("Escape");
    assert.equal((await position())?.x, 129);
  });

  it("applies filters, switches them off and removes them", async () => {
    await app.row("Wall").getByRole("gridcell").dblclick();
    const inspector = app.page.locator(".inspector");
    await inspector.getByRole("tab", { name: "Filters" }).click();
    await inspector.getByRole("button", { name: "Add filter" }).click();
    await app.page.getByRole("menuitem", { name: "Color correction" }).click();
    const opacity = inspector.getByRole("textbox", { name: "Opacity" });
    await opacity.fill("0");
    await opacity.press("Enter");
    await until("the filter", async () => {
      const filter = (await app.source("Wall")).filters[0];
      return filter?.type === "color_correction" && filter.settings.opacity === 0;
    });
    assertColor(pixel(await app.screenshot(), 20, 1000), [0, 0, 0]);
    await inspector.getByRole("switch", { name: "Use Color correction" }).uncheck();
    await until("the switch", async () => (await app.source("Wall")).filters[0]?.enabled === false);
    assertColor(pixel(await app.screenshot(), 20, 1000), [0x20, 0x40, 0xc0]);
    await inspector.getByRole("button", { name: /^More for/ }).click();
    await app.page.getByRole("menuitem", { name: "Remove" }).click();
    await until("the end of the filter", async () => (await app.source("Wall")).filters.length === 0);
  });

  it("adds, switches, renames, duplicates and deletes scenes", async () => {
    const scenes = app.panel("Scenes");
    const names = async () => (await app.snapshot()).scenes.collection.scenes.map((s) => s.name);
    await scenes.getByRole("button", { name: "Add scene" }).click();
    const name = app.field("Name of the scene");
    await name.fill("Break");
    await name.press("Enter");
    await until("the scene", async () => (await names()).join() === "Scene,Break");
    assert.equal((await app.scene()).name, "Break");
    await scenes.getByRole("gridcell", { name: "Scene", exact: true }).click();
    await until("the switch", async () => (await app.scene()).name === "Scene");

    await scenes.getByRole("button", { name: "More for this scene" }).click();
    await app.choose("Duplicate", "With copies of its sources");
    await until("the copy", async () => (await names()).length === 3);
    assert.equal((await app.items()).length, 2);
    await scenes.getByRole("gridcell").nth(1).focus();
    await app.page.keyboard.press("Delete");
    await app.question(/^Delete/).getByRole("button", { name: "Delete" }).click();
    await until("the end of the copy", async () => (await names()).join() === "Scene,Break");
  });

  it("keeps everything for the next start", async () => {
    const before = (await app.snapshot()).scenes.collection;
    await app.quit();
    app = await App.start("scenes", { keep: true });
    assert.deepEqual((await app.snapshot()).scenes.collection, before);
    assert.equal(await app.page.getByRole("dialog").count(), 0);
    await app.row("Wall").waitFor();
  });
});
