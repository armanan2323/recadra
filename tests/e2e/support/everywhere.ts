/** Opens every window of the program, for what all of them have to pass. */
import type { App } from "./app.ts";

/** Windows below 940 x 600 are not possible. */
export const SIZES = [
  [940, 600],
  [1180, 720],
  [1900, 1000],
] as const;

const PAGES = [
  "General",
  "Recording",
  "Streaming",
  "Video",
  "Audio",
  "Encoders",
  "Hotkeys",
  "Plugins",
  "Advanced",
] as const;
const WINDOWS = [
  ["File", "Add source…"],
  ["File", "Recordings…"],
  ["Tools", "Performance…"],
  ["Tools", "Log…"],
  ["Tools", "Diagnostics report…"],
  ["Help", "Keyboard shortcuts"],
  ["Help", "Setup assistant…"],
  ["Help", "About Recadra"],
] as const;

/** Looks at the page with each window open. The source at the back has to be a picture. */
export async function everywhere(app: App, look: (where: string) => Promise<void>): Promise<void> {
  const { page, say } = app;
  await app.panel(say("Sources")).getByRole("gridcell").last().click();
  await page.getByRole("tab", { name: say("Session") }).click();
  await look("the session");
  await page.getByRole("tab", { name: say("Source"), exact: true }).click();
  for (const tab of ["Settings", "Position", "Filters"] as const) {
    await page.locator(".inspector").getByRole("tab", { name: say(tab) }).click();
    await look(`the ${tab.toLowerCase()} of a source`);
  }
  await app.menu(say("File"), say("Settings…"));
  for (const name of PAGES) {
    const pages = app.dialog(say("Settings")).getByRole("navigation");
    await pages.getByRole("button", { name: say(name) }).click();
    await look(`Settings > ${name}`);
  }
  await page.keyboard.press("Escape");
  for (const [menu, entry] of WINDOWS) {
    await app.menu(say(menu), say(entry));
    await page.getByRole("dialog").waitFor();
    await look(entry);
    await page.keyboard.press("Escape");
    await page.getByRole("dialog").waitFor({ state: "detached" });
  }
}

/** Runs in the page. Finds what lies outside of the window or of its own box. */
export function sticksOut(): string[] {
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
