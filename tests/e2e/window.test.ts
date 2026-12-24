/** The window: preview, sizes, keyboard, readable names, and what happens if parts of it fail. */
import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { App, assertColor, freePort, pixel, playbackErrors, probe, sleep, until } from "./support/app.ts";

const BLUE = { color: "#2040c0", size: { width: 1920, height: 1080 } };
/** Windows below 940 x 600 are not possible. */
const SIZES = [
  [940, 600],
  [1180, 720],
  [1900, 1000],
] as const;
const PAGES = ["General", "Recording", "Streaming", "Video", "Audio", "Encoders", "Hotkeys", "Plugins", "Advanced"];

describe("the window", () => {
  let app: App;
  before(async () => {
    app = await App.start("window");
    await app.addSource("Blue", "color", BLUE);
    await app.addSource("A source with a name that is much too long for the list", "text", { text: "Text" });
    await until("the encoder tests", async () => !(await app.snapshot()).encoders.testing, 90_000);
  });
  after(() => app.quit());

  /** Opens every window of the program and looks at the page each time. */
  const everywhere = async (look: (where: string) => Promise<void>) => {
    await app.row("Blue").getByRole("gridcell").click();
    await app.page.getByRole("tab", { name: "Session" }).click();
    await look("the session");
    await app.page.getByRole("tab", { name: "Source", exact: true }).click();
    for (const tab of ["Settings", "Position", "Filters"]) {
      await app.page.locator(".inspector").getByRole("tab", { name: tab }).click();
      await look(`the ${tab.toLowerCase()} of a source`);
    }
    await app.menu("File", "Settings…");
    for (const page of PAGES) {
      await app.dialog("Settings").getByRole("navigation").getByRole("button", { name: page }).click();
      await look(`Settings > ${page}`);
    }
    await app.page.keyboard.press("Escape");
    const windows = [
      ["File", "Add source…"],
      ["File", "Recordings…"],
      ["Tools", "Performance…"],
      ["Tools", "Log…"],
      ["Tools", "Diagnostics report…"],
      ["Help", "Keyboard shortcuts"],
      ["Help", "Setup assistant…"],
      ["Help", "About Rift Studio"],
    ] as const;
    for (const [menu, entry] of windows) {
      await app.menu(menu, entry);
      await app.page.getByRole("dialog").waitFor();
      await look(entry);
      await app.page.keyboard.press("Escape");
      await app.page.getByRole("dialog").waitFor({ state: "detached" });
    }
  };

  it("shows the live preview exactly inside its frame", async () => {
    await app.resize(1280, 800);
    // Without a selection, no handles lie above the picture.
    await app.page.getByRole("application").focus();
    await app.page.keyboard.press("Escape");
    await sleep(500);
    const box = await app.page.locator(".stage-frame").boundingBox();
    const ratio = await app.page.evaluate(() => devicePixelRatio);
    assert.ok(box);
    const file = await app.shot("preview");
    const at = (x: number, y: number) => pixel(file, Math.round(x * ratio), Math.round(y * ratio));
    const [left, top, right, bottom] = [box.x, box.y, box.x + box.width, box.y + box.height];
    const inside = 5;
    assertColor(at(left + inside, top + inside), [0x20, 0x40, 0xc0]);
    assertColor(at(right - inside - 2, bottom - inside - 2), [0x20, 0x40, 0xc0]);
    const outside = 6;
    for (const [x, y] of [
      [left - outside, top + 50],
      [right + outside - 2, top + 50],
      [left + 50, top - outside],
      [left + 50, bottom + outside - 2],
    ] as const) {
      const [r, g, b] = at(x, y);
      assert.ok(b < 0x60 && Math.abs(r - g) < 20, `the preview covers ${x}, ${y}: ${r},${g},${b}`);
    }
  });

  it("fits into every size", async () => {
    for (const [width, height] of SIZES) {
      await app.resize(width, height);
      await everywhere(async (where) => {
        assert.deepEqual(await app.page.evaluate(sticksOut), [], `${where} at ${width} x ${height}`);
      });
    }
    // Smaller ones are refused.
    assert.equal(await app.resize(300, 200), "940x600");
    await app.resize(1280, 800);
  });

  it("names every control for screen readers", async () => {
    const control =
      /^\s*- (button|textbox|searchbox|combobox|checkbox|switch|radio|slider|spinbutton|tab|link|menuitem\w*|separator|gridcell|row)\b(?! "| \/)/;
    await everywhere(async (where) => {
      const snapshot = await app.page.locator("body").ariaSnapshot();
      const nameless = snapshot.split("\n").filter((line) => control.test(line));
      assert.deepEqual(nameless, [], where);
      const same = await app.page.evaluate(() => {
        const ids = [...document.querySelectorAll("[id]")].map((e) => e.id);
        return ids.filter((id, n) => ids.indexOf(id) !== n);
      });
      assert.deepEqual(same, [], `${where}: ids that are used twice`);
    });
  });

  it("can be used without a mouse", async () => {
    const { page } = app;
    await page.keyboard.press("F10");
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.press("Enter");
    await page.getByRole("menu").waitFor();
    // The last entry but one opens the settings.
    await page.keyboard.press("End");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("Enter");
    const settings = app.dialog("Settings");
    await settings.waitFor();
    // The focus stays inside, however often Tab is pressed.
    for (let i = 0; i < 40; i++) {
      await page.keyboard.press("Tab");
      const inside = await page.evaluate(() => {
        const { activeElement: e } = document;
        return !e || e === document.body || e.closest("[role=dialog]") !== null;
      });
      assert.ok(inside, `Tab ${i + 1} leaves the window`);
    }
    await page.keyboard.press("Escape");
    await settings.waitFor({ state: "detached" });
    const focused = await page.evaluate(() => document.activeElement?.textContent);
    assert.equal(focused, "File", "the focus returns to where it was");
    const outline = await page.evaluate(() => {
      const e = document.activeElement;
      return e ? getComputedStyle(e).outlineStyle : "none";
    });
    assert.notEqual(outline, "none", "the focus is visible");
  });

  it("keeps the sizes of its panels", async () => {
    const mixer = app.page.getByRole("separator", { name: "Height of the audio mixer" });
    const height = async () => (await app.panel("Audio mixer").boundingBox())?.height ?? 0;
    const start = await height();
    const box = await mixer.boundingBox();
    assert.ok(box);
    const { mouse } = app.page;
    const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
    const drag = async (to: number) => {
      await mouse.move(x, y);
      await mouse.down();
      await mouse.move(x, to, { steps: 5 });
      await mouse.up();
    };
    // As far as possible in one direction. The preview keeps its place.
    await drag(0);
    assert.ok((await height()) > start + 50);
    const stage = await app.page.locator(".stage").boundingBox();
    assert.ok(stage && stage.height >= 159, `${stage?.height}`);
    const chosen = await height();
    await app.quit();
    app = await App.start("window", { keep: true });
    await app.resize(1280, 800);
    assert.ok(Math.abs((await height()) - chosen) < 2);
    await app.menu("View", "Reset panel sizes");
    await until("the usual size", async () => Math.abs((await height()) - start) < 2);
  });

  const recorded = async () => (await app.status()).recorder.recording?.output.duration_ms ?? 0;
  const record = async () => {
    await app.recordHere();
    await app.button("Record video").click();
    await until("a second", async () => (await recorded()) >= 1000);
  };
  const finish = async (seconds: number) => {
    await app.button(/^Stop recording/).click();
    await app.notice("Recording saved");
    const entry = await app.lastRecording();
    assert.equal(entry.state, "complete");
    assert.equal(playbackErrors(entry.path), "");
    const duration = Number(probe(entry.path).format.duration);
    assert.ok(duration >= seconds, `${duration} s of at least ${seconds}`);
  };

  it("records while it is minimized and comes back when it is started again", async () => {
    await record();
    await app.desktop("minimize");
    assert.equal(await app.desktop("state"), "minimized");
    const before = await recorded();
    await until("two more seconds", async () => (await recorded()) >= before + 2000);
    const again = await App.launch(app.data, await freePort());
    const code = await Promise.race([again.exit, sleep(15_000, "still running", { ref: false })]);
    assert.equal(code, 0, "a second program with the same data");
    await until("the window", async () => (await app.desktop("state")) !== "minimized");
    await finish(3);
  });

  it("continues a recording when the web view crashes", async () => {
    await record();
    await app.desktop("crash");
    await app.reconnect();
    await app.page.locator(".topbar").getByText("Recording").waitFor();
    await app.row("Blue").waitFor();
    const before = await recorded();
    await until("one more second", async () => (await recorded()) >= before + 1000);
    await finish(2);
  });
});

/** Runs in the page. Finds what lies outside of the window or of its own box. */
function sticksOut(): string[] {
  const found: string[] = [];
  const describe = (e: Element) => `${e.tagName.toLowerCase()}.${e.className} "${e.textContent.slice(0, 40)}"`;
  const clips = (e: Element) => /auto|scroll|hidden|clip/.test(getComputedStyle(e).overflow);
  for (const element of document.querySelectorAll("#root *")) {
    const box = element.getBoundingClientRect();
    if (box.width === 0 || box.height === 0 || element.closest("svg")) continue;
    let parent = element.parentElement;
    while (parent && !clips(parent)) parent = parent.parentElement;
    const limit = parent && parent !== document.body ? null : { right: innerWidth, bottom: innerHeight };
    if (limit && (box.right > limit.right + 1 || box.bottom > limit.bottom + 1 || box.left < -1 || box.top < -1)) {
      found.push(`${describe(element)} lies outside of the window`);
    }
    const text = /^(BUTTON|LABEL|H1|H2|H3|H4|DT|DD|P|SPAN|SELECT)$/.test(element.tagName);
    if (text && !clips(element) && element.scrollWidth > element.clientWidth + 1 && element.clientWidth > 0) {
      const inline = getComputedStyle(element).display === "inline";
      if (!inline) found.push(`${describe(element)} is too narrow for its content`);
    }
  }
  return found;
}
