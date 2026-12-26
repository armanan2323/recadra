import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it } from "vitest";
import { load } from "../state/app";
import { backend } from "../test/backend";
import { sampleSnapshot } from "../test/sample";
import { DraftContext, useDraft } from "./draft";
import { RecordingPage, StreamingPage } from "./pages";

function Page({ children }: { children: ReactNode }) {
  return <DraftContext value={useDraft()}>{children}</DraftContext>;
}

const choices = (name: string) =>
  [...screen.getByRole<HTMLSelectElement>("combobox", { name }).options].map((o) => o.value);

describe("the recording settings", () => {
  beforeEach(() => load(sampleSnapshot()));

  it("offer only what fits into the file format", async () => {
    const user = userEvent.setup();
    render(
      <Page>
        <RecordingPage />
      </Page>,
    );
    await user.selectOptions(screen.getByRole("combobox", { name: "Video format" }), "av1");
    await user.selectOptions(screen.getByRole("combobox", { name: "Sound format" }), "opus");
    await user.selectOptions(screen.getByRole("combobox", { name: "File format" }), "mp4");
    expect(screen.getByRole("combobox", { name: "Video format" })).toHaveProperty("value", "av1");
    expect(choices("Sound format")).toEqual(["aac", "opus", "flac"]);

    await user.selectOptions(screen.getByRole("combobox", { name: "File format" }), "mov");
    expect(screen.getByRole("combobox", { name: "Video format" })).toHaveProperty("value", "h264");
    expect(choices("Video format")).toEqual(["h264", "hevc"]);
    expect(choices("Sound format")).toEqual(["aac", "pcm"]);
  });
});

describe("the streaming settings", () => {
  it("have an address and a key for each server", async () => {
    const user = userEvent.setup();
    load(sampleSnapshot());
    render(
      <Page>
        <StreamingPage />
      </Page>,
    );
    const first = within(screen.getByRole("region", { name: "Server" }));
    const second = within(screen.getByRole("region", { name: "Second server" }));
    expect(second.queryByRole("textbox")).toBeNull();
    expect(second.getByText(/send twice as much: up to 12\.3 Mbit\/s\.$/)).toBeTruthy();
    await user.click(second.getByRole("switch"));

    await user.type(first.getByRole("textbox", { name: "Server" }), "rtmps://one.example/app");
    await user.type(second.getByRole("textbox", { name: "Server" }), "rtmp://two.example");
    expect(second.getByText(/^The address needs a host and an application/)).toBeTruthy();
    await user.type(second.getByRole("textbox", { name: "Server" }), "/app");
    expect(second.getByText(/^This connection is not encrypted/)).toBeTruthy();
    expect(first.getByRole("textbox", { name: "Server" })).toHaveProperty("value", "rtmps://one.example/app");

    await user.type(second.getByPlaceholderText("Paste your stream key"), "abc{Enter}");
    expect(backend.sent("set_stream_key")).toEqual([{ server: "second", key: "abc" }]);
    expect(first.getByPlaceholderText("Paste your stream key")).toHaveProperty("value", "");
  });
});
