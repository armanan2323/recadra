import type { AudioCodec } from "../bindings/AudioCodec";
import type { Container } from "../bindings/Container";
import type { EncoderOverview } from "../bindings/EncoderOverview";
import type { EncoderReport } from "../bindings/EncoderReport";
import type { FrameRate } from "../bindings/FrameRate";
import type { Profile } from "../bindings/Profile";
import type { RateControl } from "../bindings/RateControl";
import type { Size } from "../bindings/Size";
import type { VideoCodec } from "../bindings/VideoCodec";
import type { VideoEncoderSettings } from "../bindings/VideoEncoderSettings";
import { type Plain, said, t } from "./text";

export const VIDEO_CODECS: Record<VideoCodec, string> = { h264: "H.264", hevc: "HEVC", av1: "AV1" };
export const AUDIO_CODECS: Record<AudioCodec, Plain> = {
  aac: "AAC",
  opus: "Opus",
  flac: "FLAC (lossless)",
  pcm: "Uncompressed",
};
export const CONTAINERS: Record<Container, string> = {
  mkv: "MKV",
  mp4: "MP4",
  mov: "MOV",
};

/** What each kind of file can hold, as in `recadra-project`. */
export const CONTAINER_VIDEO: Record<Container, VideoCodec[]> = {
  mkv: ["h264", "hevc", "av1"],
  mp4: ["h264", "hevc", "av1"],
  mov: ["h264", "hevc"],
};
export const CONTAINER_AUDIO: Record<Container, AudioCodec[]> = {
  mkv: ["aac", "opus", "flac", "pcm"],
  mp4: ["aac", "opus", "flac"],
  mov: ["aac", "pcm"],
};

export const hasBitrate = (codec: AudioCodec): boolean => codec === "aac" || codec === "opus";

/** The pictures that an encoder gets. */
export interface Pictures {
  size: Size;
  fps: FrameRate;
}

/**
 * The encoders that work, in the order in which `recadra-encoding` tries them. Those that were
 * too slow for these pictures in their test, which uses 1280 x 720, come last.
 */
export function available(
  overview: EncoderOverview,
  codec: VideoCodec,
  { size, fps }: Pictures,
): EncoderReport[] {
  const needed = (size.width * size.height * fps.num) / fps.den / (1280 * 720);
  const slow = (r: EncoderReport) => Number(r.state === "available" && r.fps < needed);
  return overview.reports
    .filter((r) => r.codec === codec && r.state === "available")
    .sort((a, b) => slow(a) - slow(b));
}

/** Highest bit rate that an encoder may use, in kbit/s. Nothing for constant quality. */
export function videoBitrate(rate: RateControl): number | null {
  switch (rate.mode) {
    case "cbr":
      return rate.kbps;
    case "vbr":
      return rate.kbps;
    case "quality":
      return null;
  }
}

export const trackCount = (tracks: number): number =>
  [0, 1, 2, 3, 4, 5].filter((n) => (tracks >> n) & 1).length;

/** Seconds that fit into some free space. Nothing if the size cannot be predicted. */
export function recordingTime(profile: Profile, freeBytes: number, currentKbps?: number): number | null {
  const { recording } = profile;
  const video = videoBitrate(recording.video.rate_control);
  const sound = hasBitrate(recording.audio_codec) ? recording.audio_kbps * trackCount(recording.tracks) : 1500;
  const kbps = currentKbps ?? (video === null ? null : video + sound);
  return kbps === null || kbps <= 0 ? null : (freeBytes * 8) / (kbps * 1000);
}

/** Turns the technical name of an encoder into the one that the settings show. */
export const encoderLabel = (id: string, overview: EncoderOverview): string =>
  said(overview.reports.find((r) => r.id === id)?.name ?? id);

/** Name of the encoder that will be used with these settings. */
export function encoderName(
  settings: VideoEncoderSettings,
  overview: EncoderOverview,
  pictures: Pictures,
): string {
  if (settings.encoder !== null) {
    return encoderLabel(settings.encoder, overview);
  }
  const best = available(overview, settings.codec, pictures)[0];
  if (best) return said(best.name);
  return overview.testing ? t("being tested") : t("none available");
}
