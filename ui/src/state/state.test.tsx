import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Notice } from "../bindings/Notice";
import { backend } from "../test/backend";
import { sampleSnapshot } from "../test/sample";
import { app, connect, load } from "./app";
import { LatestOnly, useLive } from "./live";
import { useNotices } from "./notices";
import { closeDialog, confirm, findSelected, openDialog, useView } from "./view";

const notice = (message: string): Notice => ({ level: "info", message, detail: null, action: null });

describe("state of the application", () => {
  const signals = { notice: vi.fn(), closeRequested: vi.fn() };
  beforeEach(() => vi.clearAllMocks());

  it("applies changes that arrive before the snapshot exactly once", async () => {
    const { settings } = sampleSnapshot();
    let answer: (value: unknown) => void = () => undefined;
    backend.on("snapshot", () => new Promise((resolve) => (answer = resolve)));
    const connected = connect(signals);
    await vi.waitFor(() => expect(backend.sent("snapshot")).toHaveLength(1));
    // Already part of the snapshot, which has revision 10.
    backend.emit({ type: "settings", data: { ...settings, snap_distance: 1 } }, 9);
    // Newer than the snapshot.
    backend.emit({ type: "settings", data: { ...settings, snap_distance: 2 } }, 11);
    answer({ ...sampleSnapshot(), notices: [notice("Hello")] });
    await connected;
    expect(app().settings.snap_distance).toBe(2);
    expect(app().revision).toBe(11);
    expect(signals.notice).toHaveBeenCalledExactlyOnceWith(notice("Hello"));
  });

  it("ignores old changes and passes on messages", async () => {
    backend.on("snapshot", sampleSnapshot);
    await connect(signals);
    const { settings } = sampleSnapshot();
    backend.emit({ type: "settings", data: { ...settings, snap_distance: 77 } }, 10);
    expect(app().settings.snap_distance).toBe(10);
    backend.emit({ type: "notice", data: notice("Saved") }, 11);
    backend.emit({ type: "close_requested" }, 12);
    backend.emit({ type: "devices" }, 13);
    expect(signals.notice).toHaveBeenCalledWith(notice("Saved"));
    expect(signals.closeRequested).toHaveBeenCalledOnce();
    expect(app().deviceChanges).toBe(1);
  });
});

describe("LatestOnly", () => {
  it("skips values that are outdated before they can be sent", async () => {
    const sent: number[] = [];
    const settled = vi.fn();
    const waiting: (() => void)[] = [];
    const queue = new LatestOnly<number>(
      (value) =>
        new Promise<void>((resolve) => {
          sent.push(value);
          waiting.push(resolve);
        }),
      settled,
    );
    queue.push(1);
    queue.push(2);
    queue.push(3);
    expect(sent).toEqual([1]);
    waiting.shift()?.();
    await vi.waitFor(() => expect(sent).toEqual([1, 3]));
    expect(settled).not.toHaveBeenCalled();
    waiting.shift()?.();
    await vi.waitFor(() => expect(settled).toHaveBeenCalledExactlyOnceWith(null));
    expect(queue.idle).toBe(true);
  });

  it("reports the last failure", async () => {
    const settled = vi.fn();
    const queue = new LatestOnly<number>(() => Promise.reject(new Error("no")), settled);
    queue.push(1);
    await vi.waitFor(() => expect(settled).toHaveBeenCalledWith(new Error("no")));
  });
});

describe("useLive", () => {
  it("shows the new value at once and the saved one after a failure", async () => {
    useNotices.setState({ list: [] });
    const { result } = renderHook(() => useLive(1, () => Promise.reject(new Error("Not possible."))));
    act(() => result.current[1](5));
    expect(result.current[0]).toBe(5);
    await vi.waitFor(() => expect(result.current[0]).toBe(1));
    expect(useNotices.getState().list.map((n) => n.message)).toEqual(["Not possible."]);
  });

  it("returns to the saved value when it has caught up", async () => {
    const send = vi.fn(() => Promise.resolve());
    const { result, rerender } = renderHook(({ saved }) => useLive(saved, send), {
      initialProps: { saved: 1 },
    });
    act(() => result.current[1](5));
    rerender({ saved: 5 });
    await vi.waitFor(() => expect(send).toHaveBeenCalledWith(5));
    rerender({ saved: 6 });
    await vi.waitFor(() => expect(result.current[0]).toBe(6));
  });
});

describe("windows and selection", () => {
  beforeEach(() => {
    load(sampleSnapshot());
    useView.setState({ dialogs: [] });
  });

  it("stacks questions and replaces windows of the same kind", async () => {
    openDialog({ type: "settings", page: "general" });
    openDialog({ type: "settings", page: "video" });
    expect(useView.getState().dialogs).toHaveLength(1);
    const answer = confirm({ title: "Sure?", message: "", action: "Yes" });
    const { dialogs } = useView.getState();
    expect(dialogs.map((d) => d.type)).toEqual(["settings", "confirm"]);
    const top = dialogs.at(-1);
    if (top?.type !== "confirm") throw new Error("no question");
    closeDialog(top.key);
    top.answer(true);
    await expect(answer).resolves.toBe(true);
    expect(useView.getState().dialogs).toHaveLength(1);
  });

  it("only finds sources that exist in the current scene", () => {
    expect(findSelected({ source: "text", item: "i1" })?.source.name).toBe("Title");
    expect(findSelected({ source: "text", item: "gone" })).toBeNull();
    expect(findSelected({ source: "mic", item: null })?.item).toBeNull();
    expect(findSelected({ source: "gone", item: null })).toBeNull();
  });
});
