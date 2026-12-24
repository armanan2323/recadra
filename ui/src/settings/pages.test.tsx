import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { load } from "../state/app";
import { sampleSnapshot } from "../test/sample";
import { DraftContext, useDraft } from "./draft";
import { RecordingPage } from "./pages";

function Page() {
  const draft = useDraft();
  return (
    <DraftContext value={draft}>
      <RecordingPage />
    </DraftContext>
  );
}

const choices = (name: string) =>
  [...screen.getByRole<HTMLSelectElement>("combobox", { name }).options].map((o) => o.value);

describe("the recording settings", () => {
  beforeEach(() => load(sampleSnapshot()));

  it("offer only what fits into the file format", async () => {
    const user = userEvent.setup();
    render(<Page />);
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
