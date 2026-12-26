/** Where a stream goes. */
import type { ProfileState } from "../bindings/ProfileState";
import type { StreamServer } from "../bindings/StreamServer";
import type { StreamSettings } from "../bindings/StreamSettings";
import type { StreamStatus } from "../bindings/StreamStatus";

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
