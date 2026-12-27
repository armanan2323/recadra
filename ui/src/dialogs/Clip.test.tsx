import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ClipSource } from "../bindings/ClipSource";
import type { RecordingEntry } from "../bindings/RecordingEntry";
import { recordingMenu } from "../panels/Session";
import { load } from "../state/app";
import { setStatus } from "../state/status";
import { useView } from "../state/view";
import { backend } from "../test/backend";
import { sampleSnapshot, sampleStatus } from "../test/sample";
import { Dialogs } from "./Dialogs";
import { ClipDialog } from "./Clip";
import { RecordingsDialog } from "./Recordings";

const recording: RecordingEntry = {
  id: "r1",
  path: "D:\\Videos\\Game.mkv",
  started_at: "2026-12-26T10:00:00Z",
  duration_ms: 600_000,
  size_bytes: 1_000_000,
  video: { codec: "H.264", encoder: "", size: { width: 1920, height: 1080 }, fps: 60 },
  state: "complete",
  note: null,
};

const source: ClipSource = {
  duration_ms: 600_000,
  size: { width: 1920, height: 1080 },
  fps: 60,
  tracks: ["Everything", ""],
};

const open = async (values: Partial<ClipSource> = {}) => {
  backend.on("clip_source", () => ({ ...source, ...values }));
  const onClose = vi.fn();
  render(<ClipDialog recording="r1" onClose={onClose} />);
  await screen.findByRole("button", { name: "Create clip" });
  return onClose;
};

const create = async () => {
  await userEvent.click(screen.getByRole("button", { name: "Create clip" }));
  return backend.sent("create_clip").at(-1);
};

const field = (name: string) => screen.getByRole("textbox", { name });

const type = async (name: string, text: string) => {
  await userEvent.clear(field(name));
  await userEvent.type(field(name), `${text}{Enter}`);
};

beforeEach(() => {
  const snapshot = sampleSnapshot();
  load({ ...snapshot, library: { entries: [recording] } });
  useView.setState({ dialogs: [] });
  // jsdom has no player.
  vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(async function (
    this: HTMLMediaElement,
  ) {
    fireEvent.play(this);
    await Promise.resolve();
  });
  vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(function (this: HTMLMediaElement) {
    fireEvent.pause(this);
  });
});

describe("the dialog for clips", () => {
  it("creates a clip with typed times and the chosen sound", async () => {
    const onClose = await open();
    expect(field("Start")).toHaveProperty("value", "0:00.00");
    expect(field("End")).toHaveProperty("value", "0:30.00");
    await type("Start", "1:20,5");
    // The length stays, because the start has passed the end.
    expect(field("End")).toHaveProperty("value", "1:50.50");
    await type("End", "95");
    await userEvent.selectOptions(screen.getByRole("combobox", { name: "Sound" }), "Track 2");
    screen.getByText("This window always plays the first track.");
    expect(await create()).toEqual({
      recording: "r1",
      clip: { start_ms: 80_500, end_ms: 95_000, picture: { type: "original" }, track: 1 },
    });
    await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  });

  it("does not take times that make no sense", async () => {
    await open();
    await userEvent.clear(field("End"));
    await userEvent.type(field("End"), "20:00");
    expect(field("End").getAttribute("aria-invalid")).toBe("true");
    await userEvent.tab();
    expect(field("End")).toHaveProperty("value", "0:30.00");
  });

  it("cuts a vertical part out of the picture", async () => {
    await open();
    await userEvent.click(screen.getByRole("radio", { name: "Vertical" }));
    const frame = screen.getByRole("slider", { name: "Part of the picture" });
    expect(frame.style.left).toMatch(/^34\.1/);
    frame.focus();
    await userEvent.keyboard("{ArrowRight}{Shift>}{ArrowRight}{/Shift}");
    expect(frame.getAttribute("aria-valuenow")).toBe("61");
    const args = await create();
    expect(args).toMatchObject({ clip: { picture: { type: "vertical_part" }, track: 0 } });
    expect((args as { clip: { picture: { position: number } } }).clip.picture.position).toBeCloseTo(0.61);
  });

  it("can show the whole picture in a vertical clip without sound", async () => {
    await open();
    await userEvent.click(screen.getByRole("radio", { name: "Vertical" }));
    await userEvent.click(screen.getByRole("radio", { name: "Show all" }));
    expect(screen.queryByRole("slider", { name: "Part of the picture" })).toBeNull();
    await userEvent.selectOptions(screen.getByRole("combobox", { name: "Sound" }), "No sound");
    expect(await create()).toMatchObject({
      clip: { picture: { type: "vertical_whole" }, track: null },
    });
  });

  it("warns when a vertical clip is too long for a Short", async () => {
    await open();
    await userEvent.click(screen.getByRole("radio", { name: "Vertical" }));
    expect(screen.queryByText(/up to 3 minutes/)).toBeNull();
    await type("End", "3:10");
    screen.getByText(/up to 3 minutes/);
  });

  it("keeps all tracks when nothing is encoded again", async () => {
    await open();
    await userEvent.click(screen.getByRole("switch", { name: "Copy without encoding again" }));
    const sound = screen.getByRole("combobox", { name: "Sound" });
    expect(sound).toHaveProperty("disabled", true);
    within(sound).getByText("All tracks");
    expect(await create()).toMatchObject({ clip: { picture: { type: "copy" } } });
  });

  it("chooses the part while the recording plays", async () => {
    await open();
    const video = screen.getByLabelText("Recording");
    expect(video.getAttribute("src")).toBe("http://recording.localhost/r1");
    const position = screen.getByRole("slider", { name: "Position" });
    position.focus();
    await userEvent.keyboard("{Shift>}{ArrowRight}{ArrowRight}{/Shift}{ArrowRight}");
    expect(position.getAttribute("aria-valuetext")).toBe("0:02.10");
    expect((video as HTMLVideoElement).currentTime).toBeCloseTo(2.1);
    await userEvent.click(screen.getByRole("button", { name: "Start here" }));
    expect(field("Start")).toHaveProperty("value", "0:02.10");
    await userEvent.click(screen.getByRole("button", { name: "Play" }));
    await userEvent.click(await screen.findByRole("button", { name: "Pause" }));
    screen.getByRole("button", { name: "Play" });
    const end = screen.getByRole("slider", { name: "End of the clip" });
    end.focus();
    await userEvent.keyboard("{ArrowLeft}");
    expect(field("End")).toHaveProperty("value", "0:29.90");
  });

  describe("looks for one place after the other", () => {
    /** A player that takes its time to find a place. */
    const slowPlayer = async () => {
      await open();
      const video = screen.getByLabelText<HTMLVideoElement>("Recording");
      let [time, seeking] = [0, false];
      Object.defineProperties(video, {
        seeking: { get: () => seeking },
        currentTime: { get: () => time, set: (value: number) => ([time, seeking] = [value, true]) },
      });
      const arrive = () => (seeking = false);
      const report = () => fireEvent.seeked(video);
      return { now: () => [time, seeking], arrive, report };
    };

    it("and leaves out the ones in between", async () => {
      const { now, arrive, report } = await slowPlayer();
      await type("Start", "60");
      await type("Start", "120");
      await type("Start", "180");
      expect(now()).toEqual([60, true]);
      screen.getByText("3:00.00 / 10:00.00");
      arrive();
      report();
      expect(now()).toEqual([180, true]);
      arrive();
      report();
      expect(now()).toEqual([180, false]);
    });

    it("even if the player reports a place late", async () => {
      const { now, arrive, report } = await slowPlayer();
      await type("Start", "60");
      arrive();
      await type("Start", "120");
      await type("Start", "180");
      report();
      expect(now()).toEqual([120, true]);
      arrive();
      report();
      expect(now()).toEqual([180, true]);
    });

    it("and never goes back to an older one", async () => {
      const { now, arrive, report } = await slowPlayer();
      await type("Start", "60");
      await type("Start", "120");
      arrive();
      await type("Start", "180");
      report();
      expect(now()).toEqual([180, true]);
      arrive();
      report();
      expect(now()).toEqual([180, false]);
    });
  });

  it("shows single pictures when the window cannot play the recording", async () => {
    await open();
    fireEvent.error(screen.getByLabelText("Recording"));
    const picture = await screen.findByRole("img", { name: "Picture of the recording" });
    expect(picture.getAttribute("src")).toBe(
      "http://recording.localhost/r1?at=0&height=720&exact=1",
    );
    screen.getByText(/cannot play the format/);
    expect(screen.getByRole("button", { name: "Play" })).toHaveProperty("disabled", true);
    expect(await create()).toMatchObject({ clip: { start_ms: 0, end_ms: 30_000 } });
  });

  it("does not play sound alone when only the picture has an unknown format", async () => {
    await open();
    const video = screen.getByLabelText<HTMLVideoElement>("Recording");
    vi.spyOn(video, "videoWidth", "get").mockReturnValue(1920);
    fireEvent.loadedMetadata(video);
    expect(screen.queryByText(/cannot play the format/)).toBeNull();
    vi.spyOn(video, "videoWidth", "get").mockReturnValue(0);
    fireEvent.loadedMetadata(video);
    await screen.findByRole("img", { name: "Picture of the recording" });
  });

  it("stays open when the clip cannot be created", async () => {
    const onClose = await open();
    backend.fail("create_clip", { kind: "io", message: "The disk is full." });
    await create();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("says why a recording cannot be used", async () => {
    backend.fail("clip_source", {
      kind: "invalid_input",
      message: "The recording is not complete. Repair it first.",
    });
    render(<ClipDialog recording="r1" onClose={() => undefined} />);
    await screen.findByText("The recording is not complete. Repair it first.");
    expect(screen.queryByRole("button", { name: "Create clip" })).toBeNull();
  });
});

describe("clips in the list of recordings", () => {
  it("are created from there and show their progress", async () => {
    backend.on("clip_source", () => source);
    backend.on("missing_recordings", () => []);
    const job = (id: number, progress: number) =>
      ({ id, kind: "clip", recording: "r1", state: { state: "running", progress } }) as const;
    render(<RecordingsDialog onClose={() => undefined} />);
    render(<Dialogs />);
    act(() => setStatus({ ...sampleStatus(), jobs: [job(1, 0.25), job(2, 0.5)] }));
    screen.getByText("Creating a clip 25%");
    await userEvent.click(screen.getAllByRole("button", { name: "Cancel" })[1] as HTMLElement);
    expect(backend.sent("cancel_job")).toEqual([{ job: 2 }]);
    const opener = screen.getByRole("button", { name: "Create a clip" });
    await userEvent.click(opener);
    // The window changes once the recording is open. Both give the focus back.
    await screen.findByRole("button", { name: "Create clip" });
    expect(document.activeElement).toBe(screen.getAllByRole("button", { name: "Play" }).at(-1));
    const editor = screen.getByRole("dialog", { name: "Create a clip" });
    await userEvent.click(within(editor).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog", { name: "Create a clip" })).toBeNull();
    expect(document.activeElement).toBe(opener);
  });

  it("need a complete file", () => {
    const entry = (missing: boolean, state: RecordingEntry["state"] = "complete") =>
      recordingMenu({ ...recording, state }, missing).find(
        (e) => e !== "line" && e.label === "Create a clip…",
      );
    expect(entry(false)).toMatchObject({ disabled: false });
    expect(entry(true)).toMatchObject({ disabled: true });
    expect(entry(false, "recording")).toMatchObject({ disabled: true });
  });
});
