import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";
import type { AppSettings } from "./bindings/AppSettings";
import type { Edit } from "./bindings/Edit";
import type { HotkeyScope } from "./bindings/HotkeyScope";
import type { InputStatus } from "./bindings/InputStatus";
import type { NetworkStatus } from "./bindings/NetworkStatus";
import type { Profile } from "./bindings/Profile";
import type { RecorderPhase } from "./bindings/RecorderPhase";
import type { ReplayStatus } from "./bindings/ReplayStatus";
import type { Snapshot } from "./bindings/Snapshot";
import type { StreamServer } from "./bindings/StreamServer";
import { defaultKind } from "./lib/sources";
import { load } from "./state/app";
import { useNotices } from "./state/notices";
import { setStatus } from "./state/status";
import { DEFAULT_SIZES, inspect, openDialog, useView } from "./state/view";
import { backend } from "./test/backend";
import { item, sampleSnapshot, sampleStatus, session, source } from "./test/sample";

/** Shows the whole page. The stand-in for the application keeps what is saved. */
function start(change: (snapshot: Snapshot) => void = () => undefined): Snapshot {
  const snapshot = sampleSnapshot();
  change(snapshot);
  const update = () => act(() => load(snapshot));
  backend.on("set_settings", ({ settings }) => {
    snapshot.settings = settings as AppSettings;
    update();
  });
  backend.on("set_profile", ({ profile }) => {
    snapshot.profile = { ...snapshot.profile, profile: profile as Profile };
    update();
  });
  backend.on("displays", () => [
    { id: "d1", name: "Left", x: 0, y: 0, width: 1920, height: 1080, primary: false },
    { id: "d2", name: "Right", x: 1920, y: 0, width: 2560, height: 1440, primary: true },
  ]);
  backend.on("audio_devices", () => [{ id: "m1", name: "Headset", default: true }]);
  backend.on("check_hotkeys", () => []);
  backend.on("edit", () => ({ scene: null, source: "new", item: "new-item", filter: null }));
  load(snapshot);
  setStatus(sampleStatus());
  render(<App />);
  return snapshot;
}

const edits = () => backend.sent("edit").map((args) => args["edit"] as Edit);
const button = (name: string | RegExp) => screen.getByRole("button", { name });
/** Presses a key by its Windows key code, which `userEvent` does not send. */
const press = (keyCode: number, modifiers: object = {}) =>
  fireEvent.keyDown(document.activeElement ?? document.body, { keyCode, ...modifiers });

beforeEach(() => {
  useView.setState({
    selection: null,
    side: "session",
    inspector: "settings",
    dialogs: [],
    sizes: DEFAULT_SIZES,
    renaming: null,
  });
  useNotices.setState({ list: [] });
});

describe("the window", () => {
  it("shows scenes, sources, sound and the session", () => {
    start();
    for (const name of ["Scenes", "Sources", "Audio mixer"]) {
      expect(screen.getByRole("region", { name })).toBeTruthy();
    }
    expect(screen.getByRole("gridcell", { name: "Title, Text" })).toBeTruthy();
    expect(within(screen.getByRole("region", { name: "Audio mixer" })).getByText("Microphone")).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("asks before it removes a source", async () => {
    start();
    await userEvent.click(screen.getByRole("gridcell", { name: "Title, Text" }));
    await userEvent.keyboard("{Delete}");
    await userEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
    expect(edits()).toEqual([]);
    await userEvent.keyboard("{Delete}");
    await userEvent.click(button("Remove source"));
    expect(edits()).toEqual([{ type: "remove_item", scene: "s1", item: "i1" }]);
  });

  it("performs hotkeys, but not while somebody is typing", () => {
    start(({ settings }) => {
      settings.hotkeys = [
        { action: { type: "next_scene" }, keys: "N", scope: "application" },
        { action: { type: "toggle_recording" }, keys: "F9", scope: "global" },
      ];
    });
    press(0x4e);
    expect(backend.sent("perform")).toEqual([{ action: { type: "next_scene" } }]);
    // Windows reports global hotkeys to the application, so the page must not act on them.
    press(0x78);
    act(() => openDialog({ type: "settings", page: "general" }));
    screen.getByRole("searchbox").focus();
    press(0x4e);
    expect(backend.sent("perform")).toHaveLength(1);
  });

  it("explains how to go live without a server", async () => {
    start();
    await userEvent.click(button("Go live"));
    expect(screen.getByText("Enter the server and the stream key first.")).toBeTruthy();
    expect(screen.getByRole("dialog", { name: "Settings" })).toBeTruthy();
    expect(screen.getByRole("region", { name: "Streaming" })).toBeTruthy();
    expect(backend.sent("start_streaming")).toEqual([]);
  });

  it("asks before it goes live", async () => {
    start(({ profile }) => {
      profile.stream_keys_saved = ["first"];
      profile.profile.streaming.server = "rtmps://live.example/app";
    });
    await userEvent.click(button("Go live"));
    const question = screen.getByRole("alertdialog", { name: "Go live?" });
    expect(question.textContent).toContain("rtmps://live.example/app");
    expect(backend.sent("start_streaming")).toEqual([]);
    await userEvent.click(within(question).getByRole("button", { name: "Go live" }));
    expect(backend.sent("start_streaming")).toHaveLength(1);
  });

  /** A profile that streams to two servers. */
  const both = (keys: StreamServer[]) => ({ profile }: Snapshot) => {
    profile.stream_keys_saved = keys;
    profile.profile.streaming.server = "rtmps://one.example/app";
    profile.profile.streaming.second = { enabled: true, server: "rtmp://two.example/app" };
  };

  it("names both servers before it goes live", async () => {
    start(both(["first", "second"]));
    expect(screen.getByText(/^Ready to stream to/).textContent).toBe(
      "Ready to stream to rtmps://one.example/app and rtmp://two.example/app.",
    );
    await userEvent.click(button("Go live"));
    expect(screen.getByRole("alertdialog", { name: "Go live?" }).textContent).toContain(
      "sent to rtmps://one.example/app and rtmp://two.example/app.",
    );
  });

  it("does not go live without the key of the second server", async () => {
    start(both(["first"]));
    await userEvent.click(button("Go live"));
    expect(screen.getByText(/^Enter the address and the stream key of the second server, or/)).toBeTruthy();
    expect(screen.getByRole("dialog", { name: "Settings" })).toBeTruthy();
    expect(backend.sent("start_streaming")).toEqual([]);
  });

  it("shows how each of two servers is reached", async () => {
    start(both(["first", "second"]));
    const status = sampleStatus();
    const network = {
      phase: "live" as const,
      sent_bytes: 1_000_000,
      sent_kbps: 6000,
      dropped: 0,
      congestion: 0,
      interruptions: 0,
      attempt: 0,
      max_attempts: 20,
      retry_in_ms: null,
      problem: null,
    };
    const problem = "The connection to the server was lost.";
    const show = (second: Partial<NetworkStatus>) => {
      status.streamer = {
        phase: "live",
        stream: {
          encoder: "OpenH264",
          output: session(65_000),
          servers: [
            { address: "rtmps://one.example:443/app", secure: true, network },
            { address: "rtmp://two.example:1935/app", secure: false, network: { ...network, ...second } },
          ],
        },
      };
      act(() => setStatus({ ...status }));
    };
    const tally = () => screen.getByRole("status", { name: "Recording, stream and replay" }).textContent;
    const second = () => within(screen.getByRole("region", { name: "Second server" }));

    show({});
    expect(tally()).toMatch(/^Live .*1:05.*12\.0\sMbit\/s$/);
    expect(second().getByText("rtmp://two.example:1935/app")).toBeTruthy();
    expect(second().getByText("Not encrypted, 6,000 kbit/s")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();

    show({ phase: "reconnecting", dropped: 40, interruptions: 1, attempt: 2, problem });
    expect(tally()).toMatch(/^Live on 1 of 2 .*1:05.*6,?000\skbit\/s$/);
    expect(second().getByText("Attempt 2 of 20")).toBeTruthy();
    expect(second().getByText("Interrupted")).toBeTruthy();
    expect(within(screen.getByRole("region", { name: "Server" })).queryByRole("alert")).toBeNull();
    expect(screen.getByText("40 dropped by network")).toBeTruthy();

    // After the last attempt, only the user can try it again.
    show({ phase: "failed", sent_kbps: 0, dropped: 400, interruptions: 1, attempt: 20, problem });
    expect(second().queryByText(/^Attempt/)).toBeNull();
    await userEvent.click(second().getByRole("button", { name: "Connect now" }));
    expect(backend.sent("retry_streaming")).toHaveLength(1);
  });

  it("says that it records only when the encoder is ready", () => {
    start();
    const shown = (phase: RecorderPhase) => {
      const recording = { path: "D:\\Videos\\a.mkv", output: session(65_000) };
      const status = sampleStatus();
      status.recorder = {
        phase,
        recording: phase === "idle" || phase === "starting" ? null : recording,
      } as typeof status.recorder;
      act(() => setStatus(status));
      return screen.getByRole("status", { name: "Recording, stream and replay" }).textContent.trim();
    };
    expect(shown("idle")).toBe("");
    expect(shown("starting")).toBe("Starting");
    expect(shown("recording")).toMatch(/^Recording .*1:05$/);
    expect(shown("paused")).toMatch(/^Paused .*1:05$/);
    expect(shown("finishing")).toMatch(/^Saving .*1:05$/);
  });

  it("completes the recording before it closes", async () => {
    start();
    const status = sampleStatus();
    status.recorder = {
      phase: "recording",
      recording: { path: "D:\\Videos\\a.mkv", output: session(65_000) },
    } as typeof status.recorder;
    act(() => setStatus(status));
    act(() => openDialog({ type: "close" }));
    expect(screen.getByRole("alertdialog").textContent).toContain("A recording is running");
    await userEvent.click(button("Keep it open"));
    expect(backend.sent("quit")).toEqual([]);
    act(() => openDialog({ type: "close" }));
    await userEvent.click(button("Save and close"));
    expect(backend.sent("quit")).toHaveLength(1);
    expect(screen.getByText(/Completing your recording/)).toBeTruthy();
  });

  it("asks before it closes while a clip is being created", async () => {
    start();
    const status = sampleStatus();
    const state = { state: "running", progress: 0.5 } as const;
    status.jobs = [{ id: 1, kind: "clip", recording: "r", state }];
    act(() => setStatus(status));
    await userEvent.click(screen.getByRole("menuitem", { name: "File" }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Exit" }));
    expect(backend.sent("quit")).toEqual([]);
    expect(screen.getByRole("alertdialog").textContent).toContain(
      "A new file is being created.If you close now, the new file is not completed.",
    );
    await userEvent.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Close" }));
    expect(backend.sent("quit")).toHaveLength(1);
  });
});

describe("the replay", () => {
  const shown = (change: Partial<ReplayStatus>) => {
    const status = sampleStatus();
    status.replay = { ...status.replay, phase: "on", ...change };
    act(() => setStatus(status));
  };
  const save = () => screen.getByRole<HTMLButtonElement>("button", { name: /^Save last|^Saving$/ });
  const state = () => screen.getByRole("status", { name: "Recording, stream and replay" }).textContent;

  it("is switched on by the user and says how much can be saved", async () => {
    start();
    expect(state()).toBe("");
    expect([save().textContent, save().disabled]).toEqual(["Save last 30\u00a0s", true]);
    await userEvent.click(screen.getByRole("switch", { name: "Replay" }));
    expect(backend.sent("start_replay")).toHaveLength(1);

    shown({ phase: "starting" });
    expect(screen.getByRole<HTMLInputElement>("switch", { name: "Replay" }).disabled).toBe(true);
    shown({ length_ms: 700 });
    expect([save().textContent, save().disabled]).toEqual(["Save last 30\u00a0s", true]);
    shown({ length_ms: 12_400, memory_bytes: 90 * 1024 ** 2, output: session(12_400) });
    expect(state()).toBe("Replay on");
    expect(save().textContent).toBe("Save last 12\u00a0s");
    const facts = screen.getByRole("region", { name: "Replay" }).textContent;
    expect(facts).toContain("00:12, 90.0\u00a0MB");
    await userEvent.click(save());
    expect(backend.sent("save_replay")).toHaveLength(1);

    // It begins with a complete picture and is a little longer than it has to be.
    shown({ length_ms: 31_600 });
    expect(save().textContent).toBe("Save last 30\u00a0s");
    shown({ length_ms: 31_600, saving: true });
    expect([state(), save().disabled]).toEqual(["Saving replay", true]);
    shown({});
    await userEvent.click(screen.getByRole("switch", { name: "Replay" }));
    expect(backend.sent("stop_replay")).toHaveLength(1);
  });

  it("names the key for it, or offers to set one", async () => {
    const snapshot = start();
    shown({});
    const set = (scope: HotkeyScope, problem = false) => {
      snapshot.settings.hotkeys = [{ action: { type: "save_replay" }, keys: "Ctrl+F10", scope }];
      snapshot.hotkeys = problem
        ? [{ index: 0, message: "Used by another program.", conflict: null }]
        : [];
      act(() => load({ ...snapshot }));
    };
    set("global");
    expect(screen.getByText("Ctrl+F10").parentElement?.textContent).toBe(
      "Ctrl+F10 saves it in every program.",
    );
    set("application");
    expect(screen.getByText("Ctrl+F10").parentElement?.textContent).toContain("in front");
    // A key that does not work must not be recommended.
    set("global", true);
    expect(screen.queryByText("Ctrl+F10")).toBeNull();
    await userEvent.click(button("Set a key"));
    expect(button("Set keys for: Switch the replay on or off")).toBeTruthy();
  });

  it("fixes the format of the picture, but does not hold up the end", async () => {
    start();
    shown({});
    act(() => openDialog({ type: "settings", page: "video" }));
    expect(screen.getByText(/^Stop recording, streaming and the replay/)).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    await userEvent.click(button(/^Profile: /));
    const change = screen.getByRole("menuitem", { name: "New profile…" });
    expect(change.getAttribute("aria-disabled")).toBe("true");
    await userEvent.keyboard("{Escape}");
    await userEvent.click(screen.getByRole("menuitem", { name: "File" }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Exit" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(backend.sent("quit")).toHaveLength(1);
  });

  it("has settings for its length and its sounds", async () => {
    start();
    act(() => openDialog({ type: "settings", page: "recording" }));
    const length = screen.getByRole("textbox", { name: "Keep the last" });
    await userEvent.clear(length);
    await userEvent.type(length, "90{Tab}");
    await userEvent.click(button("General"));
    await userEvent.click(screen.getByRole("switch", { name: "Play a sound for the replay" }));
    await userEvent.click(button("Save"));
    expect(backend.sent("set_profile")[0]).toMatchObject({
      profile: { recording: { replay_seconds: 90 } },
    });
    expect(backend.sent("set_settings")[0]).toMatchObject({
      settings: { replay_sounds: false, output_sounds: false },
    });
    expect(save().textContent).toBe("Save last 1:30\u00a0min");
  });
});

describe("the settings", () => {
  const open = () => press(0xbc, { ctrlKey: true });
  const distance = () => screen.getByRole<HTMLInputElement>("textbox", { name: "Snap distance" });
  const change = async (value: string) => {
    await userEvent.clear(distance());
    await userEvent.type(distance(), value);
    await userEvent.tab();
  };

  it("change nothing before they are saved", async () => {
    start();
    open();
    await change("25");
    expect(backend.sent("set_settings")).toEqual([]);
    await userEvent.click(button("Save"));
    expect(backend.sent("set_settings")).toHaveLength(1);
    expect(backend.sent("set_settings")[0]).toMatchObject({ settings: { snap_distance: 25 } });
    // The profile was not changed, so it was not saved.
    expect(backend.sent("set_profile")).toEqual([]);
    expect(button("Save")).toHaveProperty("disabled", true);
    await change("30");
    await userEvent.click(button("Discard"));
    expect(distance().value).toBe("25");
  });

  it("ask before changes are thrown away", async () => {
    start();
    open();
    await change("25");
    await userEvent.keyboard("{Escape}");
    const question = screen.getByRole("alertdialog", { name: "Discard your changes?" });
    await userEvent.click(within(question).getByRole("button", { name: "Cancel" }));
    expect(distance().value).toBe("25");
    await userEvent.keyboard("{Escape}");
    await userEvent.click(button("Discard changes"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(backend.sent("set_settings")).toEqual([]);
  });

  it("stay open with an explanation if they cannot be saved", async () => {
    start();
    backend.fail("set_settings", {
      kind: "invalid_input",
      message: "The snap distance is too large.",
    });
    open();
    await change("25");
    await userEvent.click(button("Save and close"));
    expect(screen.getByRole("alert").textContent).toBe("The snap distance is too large.");
    expect(distance().value).toBe("25");
  });

  it("are found on all pages by any of their words", async () => {
    start();
    open();
    const search = screen.getByRole("searchbox");
    const found = () =>
      within(screen.getByRole("dialog"))
        .queryAllByRole("textbox")
        .map((field) => field.closest(".setting")?.querySelector("label")?.textContent);
    await userEvent.type(search, "crf quality");
    expect(found()).toEqual(["Quality level"]);
    // Escape leaves the search first, not the settings.
    await userEvent.type(search, "{Escape}");
    expect(distance()).toBeTruthy();
    await userEvent.type(search, "nothing like this");
    expect(found()).toEqual([]);
  });

  it("take new hotkeys and show what is wrong with them", async () => {
    start();
    backend.on("check_hotkeys", ({ hotkeys }) =>
      (hotkeys as AppSettings["hotkeys"]).map((_, index) => ({
        index,
        message: `Problem ${index + 1}`,
      })),
    );
    act(() => openDialog({ type: "settings", page: "hotkeys" }));
    await userEvent.click(button("Set keys for: Next scene"));
    expect(backend.sent("suspend_hotkeys")).toEqual([{ suspended: true }]);
    press(0x11, { ctrlKey: true });
    expect(screen.getByText("Ctrl+…")).toBeTruthy();
    press(0x76, { ctrlKey: true, shiftKey: true });
    expect(backend.sent("suspend_hotkeys").at(-1)).toEqual({ suspended: false });
    expect(button(/^Next scene: Ctrl\+Shift\+F7/)).toBeTruthy();
    expect(await screen.findByText("Problem 1")).toBeTruthy();
    await userEvent.click(button("Save"));
    expect(backend.sent("set_settings")[0]).toMatchObject({
      settings: {
        hotkeys: [{ action: { type: "next_scene" }, keys: "Ctrl+Shift+F7", scope: "global" }],
      },
    });
  });
});

describe("the first start", () => {
  const first = () => start(({ settings, scenes }) => {
    settings.setup_finished = false;
    scenes.collection.scenes = [{ id: "s1", name: "Scene", items: [] }];
  });

  it("captures nothing without a choice", async () => {
    first();
    expect(screen.getByRole("dialog", { name: "Welcome to Recadra" })).toBeTruthy();
    await userEvent.click(button("Start with an empty scene"));
    expect(edits()).toEqual([]);
    expect(backend.sent("set_settings")[0]).toMatchObject({ settings: { setup_finished: true } });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("sets up display, sound and microphone", async () => {
    first();
    await vi.waitFor(() => expect(button("Set up")).toHaveProperty("disabled", false));
    await userEvent.selectOptions(screen.getByRole("combobox", { name: "Microphone" }), "Headset");
    await userEvent.click(button("Set up"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(edits()).toMatchObject([
      { type: "add_source", kind: { type: "display", settings: { display_id: "d2" } } },
      { type: "add_global_audio", kind: { type: "audio_output" } },
      { type: "add_global_audio", kind: { type: "audio_input", settings: { device_id: "m1" } } },
    ]);
    // The empty canvas takes the size of the chosen display.
    expect(backend.sent("set_profile")[0]).toMatchObject({
      profile: { video: { base: { width: 2560, height: 1440 } } },
    });
  });
});

describe("a web page", () => {
  it("is added with a complete address and the size of the canvas", async () => {
    start();
    await userEvent.click(button("Add source"));
    const dialog = screen.getByRole("dialog", { name: "Add source" });
    const add = within(dialog).getByRole("button", { name: "Add source" });
    await userEvent.click(within(dialog).getByRole("radio", { name: "Browser" }));
    expect(within(dialog).getByText("Enter the address of a page.")).toBeTruthy();
    const address = within(dialog).getByRole("textbox", { name: "Address" });
    await userEvent.type(address, "file:///C:/overlay.html");
    expect(within(dialog).getByText(/^Only addresses that start with/)).toBeTruthy();
    expect(add).toHaveProperty("disabled", true);
    await userEvent.clear(address);
    await userEvent.type(address, "www.example.com/alerts{Enter}");
    expect(edits()).toMatchObject([
      {
        type: "add_source",
        name: "example.com",
        kind: {
          type: "browser",
          settings: { url: "https://www.example.com/alerts", size: { width: 1920, height: 1080 } },
        },
      },
    ]);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("is only loaded after the whole address was entered", async () => {
    const kind = defaultKind("browser");
    if (kind.type === "browser") kind.settings.url = "https://a.example/";
    start(({ scenes }) => {
      scenes.collection.sources.push(source("page", "Alerts", kind));
      scenes.collection.scenes[0]?.items.unshift(item("page-item", "page"));
    });
    act(() => inspect({ source: "page", item: "page-item" }));
    const address = screen.getByRole<HTMLInputElement>("textbox", { name: "Address" });
    await userEvent.clear(address);
    await userEvent.type(address, "b.example/chat");
    expect(edits()).toEqual([]);
    await userEvent.keyboard("{Enter}");
    const changed = (settings: object) => ({ type: "update_source", source: "page", kind: { settings } });
    expect(edits()).toMatchObject([changed({ url: "https://b.example/chat" })]);
    // Styles count when the field is left, because Enter starts a new line there.
    const styles = screen.getByRole("textbox", { name: "Styles (CSS)" });
    await userEvent.clear(styles);
    await userEvent.type(styles, "p {{ }{Enter}");
    expect(edits()).toHaveLength(1);
    await userEvent.tab();
    expect(edits()[1]).toMatchObject(changed({ css: "p { }\n" }));
  });

  it("can be loaded again", async () => {
    start(({ scenes }) => {
      scenes.collection.sources.push(source("page", "Alerts", defaultKind("browser")));
      scenes.collection.scenes[0]?.items.unshift(item("page-item", "page"));
    });
    act(() => inspect({ source: "page", item: "page-item" }));
    expect(screen.queryByRole("button", { name: "Load page again" })).toBeNull();
    const show = (status: InputStatus) =>
      act(() => {
        const all = sampleStatus();
        all.engine.graphics.sources.push({ source: "page", status, size: null, media: null });
        setStatus(all);
      });
    show({ state: "live" });
    await userEvent.click(button("Load page again"));
    show({ state: "failed", reason: "The server does not have this page (error 404)." });
    expect(screen.getByRole("alert").textContent).toContain("error 404");
    await userEvent.click(button("Try again"));
    expect(backend.sent("reopen_source")).toEqual([{ source: "page" }, { source: "page" }]);
  });
});

describe("adding a source", () => {
  it("needs what the source cannot do without", async () => {
    start();
    await userEvent.click(button("Add source"));
    const dialog = screen.getByRole("dialog", { name: "Add source" });
    await userEvent.click(within(dialog).getByRole("radio", { name: "Image" }));
    expect(within(dialog).getByText("Choose a file.")).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: "Add source" })).toHaveProperty("disabled", true);
    backend.on("choose_file", () => "D:\\Pictures\\Logo large.png");
    await userEvent.click(within(dialog).getByRole("button", { name: /^Choose/ }));
    expect(within(dialog).getByRole<HTMLInputElement>("textbox", { name: "Name" }).value).toBe("Logo large");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add source" }));
    expect(edits()).toMatchObject([
      {
        type: "add_source",
        scene: "s1",
        name: "Logo large",
        kind: { type: "image", settings: { path: "D:\\Pictures\\Logo large.png" } },
      },
    ]);
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
