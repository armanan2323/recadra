import { describe, expect, it } from "vitest";
import type { EncoderReport } from "../bindings/EncoderReport";
import { sampleSnapshot } from "../test/sample";
import { encoderName } from "./encoding";

describe("the automatic encoder", () => {
  const { encoders, profile } = sampleSnapshot();
  const works = (id: string, name: string, fps: number): EncoderReport => ({
    id,
    name,
    codec: "h264",
    family: "qsv",
    hardware: true,
    has_presets: true,
    state: "available",
    fps,
  });
  // The application sorts them, and the first one belongs to the graphics card in use.
  encoders.reports = [works("h264_qsv", "Quick Sync", 200), works("h264_nvenc", "NVENC", 300)];
  const settings = { ...profile.profile.recording.video, encoder: null };
  const name = (width: number, height: number, num: number) =>
    encoderName(settings, encoders, { size: { width, height }, fps: { num, den: 1 } });

  it("is the first one that works", () => {
    expect(name(1920, 1080, 60)).toBe("Quick Sync");
  });

  it("is the next one if the first was too slow in its test", () => {
    expect(name(1920, 1080, 120)).toBe("NVENC");
  });

  it("is still the first one if all of them were too slow", () => {
    expect(name(3840, 2160, 60)).toBe("Quick Sync");
  });
});
