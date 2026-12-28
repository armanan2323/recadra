/** Where a stream goes. */
import type { ProfileState } from "../bindings/ProfileState";
import type { StreamServer } from "../bindings/StreamServer";
import type { StreamService } from "../bindings/StreamService";
import type { StreamSettings } from "../bindings/StreamSettings";
import type { StreamStatus } from "../bindings/StreamStatus";
import type { Plain } from "./text";

interface Service {
  name: string;
  address: string;
  /** What it wants before the first stream. */
  needs: Plain;
}

/** Services whose address nobody has to look up. The program knows the pages with their keys. */
export const SERVICES: Record<StreamService, Service> = {
  youtube: {
    name: "YouTube",
    address: "rtmps://a.rtmps.youtube.com/live2",
    needs: "Verify your channel with a phone number first. YouTube can take up to 24 hours before it allows the first stream.",
  },
  twitch: {
    name: "Twitch",
    // The entry "Default" of https://ingest.twitch.tv/ingests
    address: "rtmps://ingest.global-contribute.live-video.net/app",
    needs: "Switch on two-factor authentication in your Twitch account first. Without it, Twitch accepts no stream.",
  },
};

export const SERVICE_IDS = Object.keys(SERVICES) as StreamService[];

/** Twitch lists its servers with this at the end, where the stream key would go. */
export const withoutPlaceholder = (address: string): string => address.replace(/\/\{stream_key\}\s*$/, "");

/** The service with exactly this address. The port is the usual one for `rtmps`. */
export function serviceOf(address: string): StreamService | null {
  const text = withoutPlaceholder(address).trim().replace(/:443(?=\/)|\/+$/g, "");
  return SERVICE_IDS.find((id) => SERVICES[id].address === text) ?? null;
}

/** Whether two addresses belong to the same service, as far as they tell. */
export const sameService = (a: string, b: string): boolean =>
  (serviceOf(a) ?? a.trim()) === (serviceOf(b) ?? b.trim());

export interface Destination {
  id: StreamServer;
  address: string;
  /** Its address and its stream key were entered. */
  ready: boolean;
}

/** The servers that a profile streams to. */
export function destinations({ profile, stream_keys_saved: saved }: ProfileState): Destination[] {
  const { server, second } = profile.streaming;
  const at = (id: StreamServer, text: string): Destination => {
    const address = text.trim();
    return { id, address, ready: address !== "" && saved.includes(id) };
  };
  const first = at("first", server);
  return second.enabled ? [first, at("second", second.server)] : [first];
}

/** What one copy of the stream needs at most. Nothing if the picture decides it. */
export function streamKbps({ video, audio_kbps }: StreamSettings): number | null {
  const { rate_control: rate } = video;
  if (rate.mode === "quality") return null;
  return (rate.mode === "vbr" ? rate.max_kbps : rate.kbps) + audio_kbps;
}

/** Pictures that did not reach a server. */
export const lostPictures = (stream: StreamStatus | null | undefined): number =>
  stream?.servers.reduce((sum, { network }) => sum + network.dropped, 0) ?? 0;
