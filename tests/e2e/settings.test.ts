/** The settings window, hotkeys, profiles and scene collections. */
import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { App, until } from "./support/app.ts";

describe("settings", () => {
  let app: App;
  before(async () => {
    app = await App.start("settings");
  });
  after(() => app.quit());

  const open = async (page: string) => {
    if ((await app.dialog("Settings").count()) === 0) await app.page.keyboard.press("Control+Comma");
    const settings = app.dialog("Settings");
    await settings.getByRole("navigation").getByRole("button", { name: page }).click();
    return settings;
  };
  const enter = async (field: ReturnType<App["field"]>, value: string) => {
    await field.fill(value);
    await field.press("Tab");
  };

  it("are kept only when they are saved", async () => {
    const settings = await open("General");
    const distance = settings.getByRole("textbox", { name: "Snap distance" });
    const saved = async () => (await app.snapshot()).settings;
    await enter(distance, "33");
    await settings.getByText("You have changes that are not saved.").waitFor();
    assert.equal((await saved()).snap_distance, 10);
    await settings.getByRole("button", { name: "Discard" }).click();
    assert.equal(await distance.inputValue(), "10");

    await enter(distance, "33");
    await settings.getByRole("radio", { name: "Light" }).check({ force: true });
    await open("Recording");
    await settings.getByRole("combobox", { name: "File format" }).selectOption({ label: "MP4" });
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await until("the settings", async () => (await saved()).snap_distance === 33);
    assert.equal((await app.snapshot()).profile.profile.recording.container, "mp4");
    assert.equal(await app.page.locator("html").getAttribute("data-theme"), "light");
    await settings.getByRole("button", { name: "Close" }).last().click();

    await app.quit();
    app = await App.start("settings", { keep: true });
    const { settings: now, profile } = await app.snapshot();
    assert.deepEqual([now.snap_distance, now.theme, profile.profile.recording.container], [33, "light", "mp4"]);
    assert.equal(await app.page.locator("html").getAttribute("data-theme"), "light");
  });

  it("explain values that are not possible", async () => {
    const settings = await open("Recording");
    const name = settings.getByRole("textbox", { name: "File name" });
    await name.fill("{date} {unknown}");
    await settings.getByText("There is no field {unknown}.").waitFor();
    assert.equal(await name.getAttribute("aria-invalid"), "true");
    // The application checks it again, whatever the page thinks.
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await settings.locator(".dialog-foot").getByRole("alert").waitFor();
    assert.equal((await app.snapshot()).profile.profile.recording.filename, "{date} {time}");
    await settings.getByRole("button", { name: "Discard" }).click();

    await open("Streaming");
    await settings.getByRole("combobox", { name: "Service" }).selectOption({ label: "Other" });
    const server = settings.getByRole("textbox", { name: "Server" });
    await server.fill("https://example.com/live");
    await settings.getByText(/rtmp/).first().waitFor();
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await settings.locator(".dialog-foot").getByRole("alert").waitFor();
    assert.equal((await app.snapshot()).profile.profile.streaming.server, "");
    await settings.getByRole("button", { name: "Discard" }).click();
  });

  it("know the address of a streaming service", async () => {
    const settings = await open("Streaming");
    const service = settings.getByRole("combobox", { name: "Service" });
    await service.selectOption({ label: "YouTube" });
    // It would open the browser of whoever runs this test, so nobody presses it here.
    await settings.getByRole("button", { name: "Get key" }).waitFor();
    await settings.getByRole("button", { name: "Save and close" }).click();
    await settings.waitFor({ state: "detached" });
    const { server } = (await app.snapshot()).profile.profile.streaming;
    assert.equal(server, "rtmps://a.rtmps.youtube.com/live2");
    await open("Streaming");
    assert.equal(await service.locator("option:checked").innerText(), "YouTube");
  });

  it("are found by their words", async () => {
    const settings = await open("General");
    const search = settings.getByRole("searchbox");
    await search.fill("reconnect");
    await settings.getByText("Connect again automatically").waitFor();
    assert.equal(await settings.getByRole("textbox", { name: "Snap distance" }).count(), 0);
    await search.fill("zzz");
    await settings.getByText("No setting matches").waitFor();
    await search.press("Escape");
    await settings.getByRole("textbox", { name: "Snap distance" }).waitFor();
  });

  it("apply another picture size to the running preview", async () => {
    const settings = await open("Video");
    await settings.getByRole("combobox", { name: "Canvas" }).selectOption("1280x720");
    await settings.getByRole("combobox", { name: "Output size" }).selectOption("1280x720");
    await settings.getByRole("button", { name: "Save", exact: true }).click();
    await until("the canvas", async () => (await app.status()).engine.graphics.canvas.width === 1280);
    await settings.getByRole("button", { name: "Close" }).last().click();
  });

  it("set hotkeys, refuse wrong ones and perform them", async () => {
    await app.call("edit", { edit: { type: "add_scene", name: "Second" } });
    const settings = await open("Hotkeys");
    const press = async (action: string, keys: string) => {
      await settings.getByRole("button", { name: `Set keys for: ${action}`, exact: true }).click();
      await app.page.keyboard.press(keys);
    };
    await press("Next scene", "Control+Shift+F7");
    await press("Previous scene", "Control+Shift+F7");
    await settings.getByText("Ctrl+Shift+F7 is already used for another action.").waitFor();
    await settings.getByRole("button", { name: "Remove Ctrl+Shift+F7" }).last().click();
    await settings.getByText("is already used").waitFor({ state: "detached" });
    // Global hotkeys arrive through Windows. This one works inside the window.
    await settings.getByRole("combobox", { name: /^Where/ }).selectOption({ label: "Only in Recadra" });
    await settings.getByRole("button", { name: "Save and close" }).click();
    await settings.waitFor({ state: "detached" });
    assert.deepEqual((await app.snapshot()).hotkeys, []);
    const current = async () => (await app.scene()).name;
    assert.equal(await current(), "Scene");
    await app.page.keyboard.press("Control+Shift+F7");
    await until("the next scene", async () => (await current()) === "Second");
  });

  const menu = async (name: RegExp, ...entries: string[]) => {
    await app.page.locator(".topbar").getByRole("button", { name }).click();
    await app.choose(...entries);
  };
  const name = async (title: string, value: string, action: string) => {
    const dialog = app.dialog(title);
    await dialog.getByRole("textbox", { name: "Name" }).fill(value);
    await dialog.getByRole("button", { name: action }).click();
    return dialog;
  };

  it("belong to profiles", async () => {
    await menu(/^Profile/, "New profile…");
    await (await name("New profile", "Portrait", "Create profile")).waitFor({ state: "detached" });
    const profile = async () => (await app.snapshot()).profile.profile;
    await until("the profile", async () => (await profile()).name === "Portrait");
    // It starts with the usual settings instead of those of the other profile.
    assert.equal((await profile()).recording.container, "mkv");
    await menu(/^Profile/, "New profile…");
    const dialog = await name("New profile", "portrait", "Create profile");
    await dialog.getByText('The name "Portrait" is already used.').waitFor();
    await app.page.keyboard.press("Escape");
    await menu(/^Profile/, "Default");
    await until("the old profile", async () => (await profile()).recording.container === "mp4");
    await menu(/^Profile/, "Portrait");
    await until("the new profile", async () => (await profile()).name === "Portrait");
    await menu(/^Profile/, "Delete profile");
    await app.question(/^Delete the profile/).getByRole("button", { name: "Delete profile" }).click();
    await until("the end of the profile", async () => (await app.snapshot()).profiles.length === 1);
    assert.equal((await profile()).name, "Default");
  });

  it("are separate from scene collections", async () => {
    const collection = async () => (await app.snapshot()).scenes.collection;
    const old = await collection();
    await menu(/^Scene collection/, "New scene collection…");
    await (await name("New scene collection", "Show", "Create collection")).waitFor({ state: "detached" });
    await until("the collection", async () => (await collection()).name === "Show");
    assert.deepEqual([(await collection()).scenes.length, await app.items()], [1, []]);
    await menu(/^Scene collection/, "Rename scene collection…");
    await (await name("Rename scene collection", "Interview", "Rename")).waitFor({ state: "detached" });
    await until("the name", async () => (await collection()).name === "Interview");

    await app.quit();
    app = await App.start("settings", { keep: true });
    assert.equal((await collection()).name, "Interview");
    await menu(/^Scene collection/, "Delete scene collection");
    await app.question(/^Delete/).getByRole("button", { name: "Delete collection" }).click();
    await until("the end of the collection", async () => (await collection()).id === old.id);
    assert.deepEqual((await collection()).scenes, old.scenes);
  });
});
