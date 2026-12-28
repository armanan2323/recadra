import { ExternalLink } from "lucide-react";
import { useState } from "react";
import type { ChannelLayout } from "../bindings/ChannelLayout";
import type { FrameRate } from "../bindings/FrameRate";
import type { ScaleFilter } from "../bindings/ScaleFilter";
import type { StreamServer } from "../bindings/StreamServer";
import type { StreamService } from "../bindings/StreamService";
import type { Theme } from "../bindings/Theme";
import * as commands from "../bindings/commands";
import { Button } from "../components/Button";
import { LanguageSelect } from "../components/LanguageSelect";
import { NumberInput, Segments, Select, TextInput } from "../components/fields";
import { AudioDevicePicker, PathPicker } from "../inspector/pickers";
import { TrackBoxes } from "../inspector/SoundForm";
import {
  AUDIO_CODECS,
  CONTAINERS,
  CONTAINER_AUDIO,
  CONTAINER_VIDEO,
  hasBitrate,
} from "../lib/encoding";
import { exampleName } from "../lib/filename";
import { bytes, fps, kbps, withUnit } from "../lib/format";
import {
  SERVICES,
  SERVICE_IDS,
  sameService,
  serviceOf,
  streamKbps,
  withoutPlaceholder,
} from "../lib/streaming";
import { type Plain, said, t } from "../lib/text";
import { useApp } from "../state/app";
import { useLoaded } from "../state/loaded";
import { attempt } from "../state/notices";
import { useStatus } from "../state/status";
import { confirm } from "../state/view";
import { useSettingsDraft } from "./draft";
import { EncoderFields, Found, Group, SettingField, SettingToggle, SizeChoice } from "./parts";

export function GeneralPage() {
  const { settings: s, setSettings: set } = useSettingsDraft();
  return (
    <>
      <Group title={t("Appearance")}>
        <SettingField label={t("Language (Язык)")} words="russian english translation">
          <LanguageSelect value={s.language} onChange={(language) => set({ language })} />
        </SettingField>
        <SettingField label={t("Theme")} words="dark light colors">
          <Segments<Theme>
            label={t("Theme")}
            value={s.theme}
            options={[
              { value: "dark", label: t("Dark") },
              { value: "light", label: t("Light") },
              { value: "system", label: t("Same as Windows") },
            ]}
            onChange={(theme) => set({ theme })}
          />
        </SettingField>
      </Group>
      <Group title={t("Questions")}>
        <SettingToggle
          label={t("Ask before going live and before ending a stream")}
          words="confirm"
          checked={s.confirm_streaming}
          onChange={(confirm_streaming) => set({ confirm_streaming })}
        />
        <SettingToggle
          label={t("Ask before stopping a recording")}
          words="confirm"
          checked={s.confirm_stop_recording}
          onChange={(confirm_stop_recording) => set({ confirm_stop_recording })}
        />
      </Group>
      <Group title={t("Preview")}>
        <SettingToggle
          label={t("Show the preview")}
          hint={t("Turning it off lowers the load on the graphics card a little.")}
          checked={s.preview_enabled}
          onChange={(preview_enabled) => set({ preview_enabled })}
        />
        <SettingToggle
          label={t("Leave this window out of display captures")}
          words="hide mirror"
          hint={t("Avoids an endless picture in the picture. Other programs cannot record this window either while a display is captured.")}
          checked={s.hide_from_capture}
          onChange={(hide_from_capture) => set({ hide_from_capture })}
        />
        <SettingToggle
          label={t("Snap sources to edges")}
          hint={t("Hold Ctrl while you move a source to place it freely.")}
          checked={s.snapping}
          onChange={(snapping) => set({ snapping })}
        />
        <SettingField label={t("Snap distance")}>
          <NumberInput
            value={s.snap_distance}
            onChange={(snap_distance) => set({ snap_distance })}
            min={0}
            max={200}
            unit="px"
            disabled={!s.snapping}
          />
        </SettingField>
      </Group>
      <Group title={t("Sounds")}>
        <SettingToggle
          label={t("Play a sound for the replay")}
          words="signal beep hotkey"
          hint={t("Tells you during a game whether your key has worked. If you record or stream the sound of the computer, it contains this sound.")}
          checked={s.replay_sounds}
          onChange={(replay_sounds) => set({ replay_sounds })}
        />
        <SettingToggle
          label={t("Play a sound when a recording or stream starts or ends")}
          words="signal beep hotkey"
          hint={t("The sound at the start is part of the recording or stream if it contains the sound of the computer.")}
          checked={s.output_sounds}
          onChange={(output_sounds) => set({ output_sounds })}
        />
      </Group>
    </>
  );
}

const FIELDS = [
  "date",
  "time",
  "scene",
  "profile",
  "resolution",
  "fps",
  "year",
  "month",
  "day",
  "hour",
  "minute",
  "second",
];

export function RecordingPage() {
  const { profile, setSection, settings, setSettings } = useSettingsDraft();
  const r = profile.recording;
  const set = (change: Partial<typeof r>) => setSection("recording", change);
  const free = useStatus((s) => s?.free_bytes ?? null);
  const replaying = useStatus((s) => !!s && s.replay.phase !== "off");
  const example = exampleName(r.filename, profile);
  const codecs = CONTAINER_AUDIO[r.container];
  return (
    <>
      <Group title={t("File")}>
        <Found words="folder directory path save location">
          <PathPicker
            label={t("Folder")}
            choice="folder"
            value={r.directory}
            empty={t("Videos folder of Windows")}
            hint={free === null ? undefined : t("{free} free on the drive in use", { free: bytes(free) })}
            onChange={(directory) => set({ directory })}
          />
        </Found>
        <SettingField
          label={t("File name")}
          words="template pattern"
          error={"problem" in example ? example.problem : null}
          hint={
            <>
              {t("Example: {name}", { name: `${"name" in example ? example.name : ""}.${r.container}` })}
              <br />
              {t("Fields: {fields}", { fields: FIELDS.map((f) => `{${f}}`).join(" ") })}
            </>
          }
        >
          <TextInput value={r.filename} onChange={(filename) => set({ filename })} maxLength={200} />
        </SettingField>
        <SettingField
          label={t("File format")}
          words="container mkv mp4 mov"
          hint={
            r.container === "mkv"
              ? t("Works with every kind of video and sound. A crash costs only the last one or two seconds.")
              : t("Not every kind of video and sound fits into {format} files. A crash costs only the last one or two seconds.", { format: CONTAINERS[r.container] })
          }
        >
          <Select
            value={r.container}
            options={[
              { value: "mkv", label: t("MKV (recommended)") },
              { value: "mp4", label: CONTAINERS.mp4 },
              { value: "mov", label: CONTAINERS.mov },
            ]}
            onChange={(container) =>
              set({
                container,
                video: CONTAINER_VIDEO[container].includes(r.video.codec)
                  ? r.video
                  : { ...r.video, codec: "h264", encoder: null },
                audio_codec: CONTAINER_AUDIO[container].includes(r.audio_codec) ? r.audio_codec : "aac",
              })
            }
          />
        </SettingField>
        {r.container === "mkv" && (
          <SettingToggle
            label={t("Also create an MP4 file afterwards")}
            words="remux convert"
            hint={t("Copies picture and sound without encoding them again. The MKV file stays.")}
            checked={r.remux_to_mp4}
            onChange={(remux_to_mp4) => set({ remux_to_mp4 })}
          />
        )}
      </Group>
      <Group title={t("Picture")}>
        <SettingField label={t("Size")} words="resolution scale">
          <SizeChoice
            value={r.size}
            onChange={(size) => set({ size })}
            inherit={{ label: t("Output size"), size: profile.video.output }}
          />
        </SettingField>
        <EncoderFields
          value={r.video}
          pictures={{ size: r.size ?? profile.video.output, fps: profile.video.fps }}
          codecs={CONTAINER_VIDEO[r.container]}
          onChange={(change) => set({ video: { ...r.video, ...change } })}
        />
      </Group>
      <Group title={t("Sound")}>
        <SettingField label={t("Sound format")} words="audio codec aac opus flac pcm">
          <Select
            value={r.audio_codec}
            options={codecs.map((value) => ({ value, label: t(AUDIO_CODECS[value]) }))}
            onChange={(audio_codec) => set({ audio_codec })}
          />
        </SettingField>
        {hasBitrate(r.audio_codec) && (
          <SettingField label={t("Bit rate per track")} words="audio kbps">
            <NumberInput
              value={r.audio_kbps}
              onChange={(audio_kbps) => set({ audio_kbps })}
              min={32}
              max={512}
              step={16}
              unit="kbit/s"
            />
          </SettingField>
        )}
        <SettingField
          label={t("Recorded tracks")}
          words="audio multiple"
          error={r.tracks === 0 ? t("Select at least one track.") : null}
          hint={t("Choose in the sound settings of each source which tracks it belongs to.")}
        >
          <TrackBoxes
            label={t("Recorded tracks")}
            names={profile.audio.track_names}
            value={r.tracks}
            onChange={(tracks) => set({ tracks })}
          />
        </SettingField>
      </Group>
      <Group title={t("Replay")}>
        <SettingField
          label={t("Keep the last")}
          words="replay length seconds buffer instant clip memory"
          hint={
            <>
              {t("This much stays in memory while the replay is on, but never more than 1 GB. Nothing is written to the disk before you save it.")}
              {replaying &&
                ` ${t("Other changes on this page apply to the replay when you switch it on again.")}`}
            </>
          }
        >
          <NumberInput
            value={r.replay_seconds}
            onChange={(replay_seconds) => set({ replay_seconds })}
            min={5}
            max={300}
            step={5}
            unit="s"
          />
        </SettingField>
      </Group>
      <Group title={t("Disk space")}>
        <SettingField label={t("Warn below")} words="disk space free">
          <NumberInput
            value={settings.disk_warning_mb}
            onChange={(disk_warning_mb) => setSettings({ disk_warning_mb })}
            min={100}
            max={1_000_000}
            step={100}
            unit="MB"
          />
        </SettingField>
        <SettingField
          label={t("Stop recording below")}
          words="disk space free"
          hint={t("Leaves enough space to complete the file.")}
        >
          <NumberInput
            value={settings.disk_stop_mb}
            onChange={(disk_stop_mb) => setSettings({ disk_stop_mb })}
            min={100}
            max={1_000_000}
            step={100}
            unit="MB"
          />
        </SettingField>
      </Group>
    </>
  );
}

/** The stream key goes straight to Windows and is never shown again. */
function StreamKeyField({ server, address }: { server: StreamServer; address: string }) {
  const { keys, setKey, saveKey, keysFor } = useSettingsDraft();
  const saved = useApp((a) => a.profile.stream_keys_saved.includes(server));
  const key = keys[server] ?? "";
  const open = !saved || keys[server] !== undefined;
  const service = serviceOf(address);
  const doubtful = saved && keysFor[server].trim() !== "" && !sameService(keysFor[server], address);
  return (
    <SettingField
      label={t("Stream key")}
      words="password secret"
      hint={
        doubtful
          ? t("Each service has a key of its own. Replace this one if it belongs to another service.")
          : t("Kept in the Windows Credential Manager for this profile. It never appears in logs, exports or reports.")
      }
    >
      {open ? (
        <form
          className="with-button"
          onSubmit={(e) => {
            e.preventDefault();
            if (key.trim()) void attempt(saveKey(server));
          }}
        >
          <TextInput
            type="password"
            value={key}
            onChange={(text) => setKey(server, text)}
            placeholder={saved ? t("New stream key") : t("Paste your stream key")}
          />
          <Button type="submit" disabled={!key.trim()}>
            {t("Save key")}
          </Button>
          {service && (
            <Button
              icon={ExternalLink}
              tip={t("Opens the page with your key in the browser")}
              onClick={() => void attempt(commands.openKeyPage(service))}
            >
              {t("Get key")}
            </Button>
          )}
          {saved && (
            <Button kind="quiet" onClick={() => setKey(server)}>
              {t("Cancel")}
            </Button>
          )}
        </form>
      ) : (
        <span className="with-button">
          <span className="saved-key">{t("A key is saved.")}</span>
          <Button onClick={() => setKey(server, "")}>{t("Replace")}</Button>
          <Button
            onClick={() =>
              void confirm({
                title: t("Delete the stream key?"),
                message: t("You need to enter it again before you can go live with this profile."),
                action: t("Delete key"),
                danger: true,
              }).then((yes) => yes && attempt(commands.deleteStreamKey(server)))
            }
          >
            {t("Delete")}
          </Button>
        </span>
      )}
    </SettingField>
  );
}

function serverProblem(server: string): string | null {
  const text = server.trim();
  if (text === "") return null;
  if (!/^rtmps?:\/\//i.test(text)) return t("The address must start with rtmp:// or rtmps://.");
  if (/[?#]/.test(text)) {
    return t("Leave out everything from the question mark on, and add it to the stream key instead.");
  }
  if (!/^rtmps?:\/\/[^/@\s]+\/+[^/\s]\S*$/i.test(text)) {
    return t("The address needs a host and an application, such as rtmps://live.example.com/app.");
  }
  return null;
}

function ServerField({ value, onChange }: { value: string; onChange: (server: string) => void }) {
  const text = value.trim();
  const encrypted = text.toLowerCase().startsWith("rtmps://");
  return (
    <SettingField
      label={t("Server")}
      words="url address rtmp rtmps ingest"
      error={serverProblem(value)}
      hint={
        text && !encrypted
          ? t("This connection is not encrypted. Use rtmps:// if your service offers it.")
          : t("Your streaming service shows the server address and the stream key in its settings.")
      }
    >
      <TextInput
        value={value}
        onChange={(server) => onChange(withoutPlaceholder(server))}
        placeholder="rtmps://server/app"
        maxLength={500}
      />
    </SettingField>
  );
}

type ServiceChoice = StreamService | "other" | "none";

/** Where a stream goes. The profile only knows the address, which says which service it is. */
function ServerFields({
  server,
  address,
  onChange,
}: {
  server: StreamServer;
  address: string;
  onChange: (address: string) => void;
}) {
  // What was entered for another service, for the way back to it.
  const [own, setOwn] = useState<string | null>(null);
  const service = serviceOf(address);
  const chosen: ServiceChoice = service ?? (address.trim() || own !== null ? "other" : "none");
  const choose = (next: ServiceChoice) => {
    if (next === "none") return;
    const kept = chosen === "other" ? address : (own ?? "");
    if (chosen === "other" || next === "other") setOwn(kept);
    onChange(next === "other" ? kept : SERVICES[next].address);
  };
  return (
    <>
      <SettingField
        label={t("Service")}
        words="server url address rtmp rtmps ingest youtube twitch"
        hint={service ? t(SERVICES[service].needs) : undefined}
      >
        <Select<ServiceChoice>
          value={chosen}
          options={[
            ...(chosen === "none" ? [{ value: chosen, label: t("Choose a service") }] : []),
            ...SERVICE_IDS.map((id) => ({ value: id, label: SERVICES[id].name })),
            { value: "other", label: t("Other|service") },
          ]}
          onChange={choose}
        />
      </SettingField>
      {chosen === "other" && <ServerField value={address} onChange={onChange} />}
      <StreamKeyField server={server} address={address} />
    </>
  );
}

export function StreamingPage() {
  const { profile, setSection } = useSettingsDraft();
  const s = profile.streaming;
  const set = (change: Partial<typeof s>) => setSection("streaming", change);
  const { reconnect, second } = s;
  const setSecond = (change: Partial<typeof second>) => set({ second: { ...second, ...change } });
  const copy = streamKbps(s);
  const setReconnect = (change: Partial<typeof reconnect>) =>
    set({ reconnect: { ...reconnect, ...change } });
  return (
    <>
      <Group title={t("Server")}>
        <ServerFields server="first" address={s.server} onChange={(server) => set({ server })} />
      </Group>
      <Group title={t("Second server")}>
        <SettingToggle
          label={t("Stream to a second service at the same time")}
          words="two both multistream simulcast"
          hint={
            copy === null
              ? t("Each server gets a copy of its own, so your internet connection has to send twice as much.")
              : t("Each server gets a copy of its own, so your internet connection has to send twice as much: up to {rate}.", {
                  rate: kbps(copy * 2),
                })
          }
          checked={second.enabled}
          onChange={(enabled) => setSecond({ enabled })}
        />
        {second.enabled && (
          <ServerFields server="second" address={second.server} onChange={(server) => setSecond({ server })} />
        )}
      </Group>
      <Group title={t("Picture")}>
        <SettingField label={t("Size")} words="resolution scale">
          <SizeChoice
            value={s.size}
            onChange={(size) => set({ size })}
            inherit={{ label: t("Output size"), size: profile.video.output }}
          />
        </SettingField>
        <EncoderFields
          streaming
          value={s.video}
          pictures={{ size: s.size ?? profile.video.output, fps: profile.video.fps }}
          onChange={(change) => set({ video: { ...s.video, ...change } })}
        />
      </Group>
      <Group title={t("Sound")}>
        <SettingField label={t("Bit rate")} words="audio kbps">
          <NumberInput
            value={s.audio_kbps}
            onChange={(audio_kbps) => set({ audio_kbps })}
            min={32}
            max={512}
            step={16}
            unit="kbit/s"
          />
        </SettingField>
        <SettingField label={t("Streamed track")} words="audio">
          <Select
            value={String(s.audio_track)}
            options={profile.audio.track_names.map((name, n) => ({ value: String(n), label: name }))}
            onChange={(track) => set({ audio_track: Number(track) })}
          />
        </SettingField>
      </Group>
      <Group title={t("After an interruption")}>
        <SettingToggle
          label={t("Connect again automatically")}
          words="reconnect retry"
          checked={reconnect.enabled}
          onChange={(enabled) => setReconnect({ enabled })}
        />
        {reconnect.enabled && (
          <>
            <SettingField label={t("First attempt after")} words="reconnect delay">
              <NumberInput
                value={reconnect.initial_delay_s}
                onChange={(initial_delay_s) =>
                  setReconnect({
                    initial_delay_s,
                    max_delay_s: Math.max(reconnect.max_delay_s, initial_delay_s),
                  })
                }
                min={1}
                max={600}
                unit="s"
              />
            </SettingField>
            <SettingField
              label={t("Longest pause")}
              words="reconnect delay backoff"
              hint={t("The pause doubles after every attempt up to this time.")}
            >
              <NumberInput
                value={reconnect.max_delay_s}
                onChange={(max_delay_s) =>
                  setReconnect({
                    max_delay_s,
                    initial_delay_s: Math.min(reconnect.initial_delay_s, max_delay_s),
                  })
                }
                min={1}
                max={600}
                unit="s"
              />
            </SettingField>
            <SettingField label={t("Attempts")} words="reconnect retries">
              <NumberInput
                value={reconnect.max_attempts}
                onChange={(max_attempts) => setReconnect({ max_attempts })}
                min={1}
                max={1000}
              />
            </SettingField>
          </>
        )}
      </Group>
    </>
  );
}

const RATES: FrameRate[] = [
  { num: 24, den: 1 },
  { num: 25, den: 1 },
  { num: 30_000, den: 1001 },
  { num: 30, den: 1 },
  { num: 50, den: 1 },
  { num: 60_000, den: 1001 },
  { num: 60, den: 1 },
  { num: 120, den: 1 },
];
const rateKey = (r: FrameRate) => `${r.num}/${r.den}`;

const SCALERS: Record<ScaleFilter, Plain> = {
  bilinear: "Bilinear (fast)",
  bicubic: "Bicubic (sharp)",
  lanczos: "Lanczos (sharpest)",
  area: "Area (for strong reduction)",
  point: "Hard pixels",
};

/** Explains why some settings cannot be changed at the moment. */
function BusyNote() {
  const busy = useStatus(
    (s) =>
      !!s &&
      (s.recorder.phase !== "idle" || s.streamer.phase !== "idle" || s.replay.phase !== "off"),
  );
  return (
    busy && (
      <div className="problem" role="status">
        <p>{t("Stop recording, streaming and the replay before you change these settings.")}</p>
      </div>
    )
  );
}

export function VideoPage() {
  const { profile, setSection } = useSettingsDraft();
  const v = profile.video;
  const set = (change: Partial<typeof v>) => setSection("video", change);
  const known = RATES.some((r) => rateKey(r) === rateKey(v.fps));
  return (
    <>
      <BusyNote />
      <Group title={t("Size and speed")}>
        <SettingField
          label={t("Canvas")}
          words="resolution base size"
          hint={t("The area on which you arrange sources. The size of your display is a good choice.")}
        >
          <SizeChoice value={v.base} onChange={(base) => base && set({ base })} />
        </SettingField>
        <SettingField
          label={t("Output size")}
          words="resolution scaled"
          hint={t("The size of recordings and streams, unless they have their own.")}
        >
          <SizeChoice value={v.output} onChange={(output) => output && set({ output })} />
        </SettingField>
        <SettingField label={t("Frame rate")} words="fps frames per second">
          <span className="stack">
            <Select
              value={known ? rateKey(v.fps) : "custom"}
              options={[
                ...RATES.map((r) => ({ value: rateKey(r), label: withUnit(fps(r), "fps") })),
                { value: "custom", label: t("Another rate") },
              ]}
              onChange={(key) =>
                set({ fps: RATES.find((r) => rateKey(r) === key) ?? { num: 48, den: 1 } })
              }
            />
            {!known && (
              <NumberInput
                label={t("Frames per second")}
                value={Math.round(v.fps.num / v.fps.den)}
                onChange={(num) => set({ fps: { num, den: 1 } })}
                min={1}
                max={240}
                unit="fps"
              />
            )}
          </span>
        </SettingField>
      </Group>
      <Group title={t("Quality")}>
        <SettingField label={t("Scaling")} words="downscale filter bicubic lanczos">
          <Select
            value={v.downscale_filter}
            options={(Object.keys(SCALERS) as ScaleFilter[]).map((value) => ({
              value,
              label: t(SCALERS[value]),
            }))}
            onChange={(downscale_filter) => set({ downscale_filter })}
          />
        </SettingField>
        <SettingField label={t("Color space")} words="bt709 bt601">
          <Select
            value={v.color_space}
            options={[
              { value: "bt709", label: "BT.709 (HD)" },
              { value: "bt601", label: "BT.601 (SD)" },
            ]}
            onChange={(color_space) => set({ color_space })}
          />
        </SettingField>
        <SettingField
          label={t("Color range")}
          words="limited full"
          hint={t("Many players show the full range with wrong brightness.")}
        >
          <Select
            value={v.color_range}
            options={[
              { value: "limited", label: t("Limited (recommended)") },
              { value: "full", label: t("Full") },
            ]}
            onChange={(color_range) => set({ color_range })}
          />
        </SettingField>
      </Group>
    </>
  );
}

const LAYOUTS: Record<ChannelLayout, Plain> = {
  mono: "Mono",
  stereo: "Stereo",
  surround51: "5.1 surround",
  surround71: "7.1 surround",
};

export function AudioPage() {
  const { profile, setSection, settings, setSettings } = useSettingsDraft();
  const a = profile.audio;
  const set = (change: Partial<typeof a>) => setSection("audio", change);
  const monitor = settings.monitor_device_id;
  return (
    <>
      <BusyNote />
      <Group title={t("Format")}>
        <SettingField label={t("Sample rate")} words="audio khz">
          <Select
            value={String(a.sample_rate)}
            options={[
              { value: "48000", label: t("48 kHz (recommended)") },
              { value: "44100", label: t("44.1 kHz") },
            ]}
            onChange={(rate) => set({ sample_rate: Number(rate) })}
          />
        </SettingField>
        <SettingField label={t("Channels")} words="audio stereo surround mono layout">
          <Select
            value={a.channels}
            options={(Object.keys(LAYOUTS) as ChannelLayout[]).map((value) => ({
              value,
              label: t(LAYOUTS[value]),
            }))}
            onChange={(channels) => set({ channels })}
          />
        </SettingField>
      </Group>
      <Group title={t("Monitoring")}>
        <SettingToggle
          label={t("Play monitored sources")}
          words="audio monitoring headphones"
          hint={t("Lets you hear sources whose headphone button is on. Use headphones, or a microphone picks up the sound again.")}
          checked={monitor !== null}
          onChange={(on) => setSettings({ monitor_device_id: on ? "" : null, monitor_device_name: "" })}
        />
        {monitor !== null && (
          <Found words="monitoring device playback headphones audio">
            <AudioDevicePicker
              flow="output"
              label={t("Playback device")}
              value={monitor}
              savedName={settings.monitor_device_name}
              hint={t("Sources that record this device are not played, because that would cause an echo.")}
              onChange={(id, name) => setSettings({ monitor_device_id: id ?? "", monitor_device_name: name })}
            />
          </Found>
        )}
      </Group>
      <Group title={t("Track names")}>
        {a.track_names.map((name, n) => (
          <SettingField key={n} label={t("Track {number}", { number: n + 1 })} words="audio name">
            <TextInput
              value={name}
              maxLength={60}
              onChange={(value) =>
                set({ track_names: a.track_names.map((old, i) => (i === n ? value : old)) })
              }
            />
          </SettingField>
        ))}
      </Group>
    </>
  );
}

export function AdvancedPage() {
  const { settings: s, setSettings: set } = useSettingsDraft();
  const list = useLoaded(commands.adapters);
  const info = useApp((a) => a.app);
  const names = (list.value ?? []).filter((a) => !a.is_software).map((a) => a.name);
  const chosen = s.graphics_adapter;
  return (
    <>
      <Group title={t("Graphics")}>
        <SettingField
          label={t("Graphics card")}
          words="gpu adapter"
          error={list.error}
          hint={t("Composes the picture. Automatic takes the card that drives your display, which leaves a second card to games.")}
        >
          <Select
            value={chosen ?? ""}
            options={[
              { value: "", label: t("Automatic") },
              ...(chosen && !names.includes(chosen)
                ? [{ value: chosen, label: list.loading ? chosen : t("{name} (not found)", { name: chosen }) }]
                : []),
              ...[...new Set(names)].map((name) => ({ value: name, label: name })),
            ]}
            onChange={(name) => set({ graphics_adapter: name === "" ? null : name })}
          />
        </SettingField>
      </Group>
      <Group title="FFmpeg">
        <Found words="ffmpeg version license encoder library">
          <p className="form-note">
            {info.ffmpeg
              ? t("Version {version} from {directory} is in use ({license}).", {
                  version: info.ffmpeg.version,
                  directory: info.ffmpeg.directory,
                  license: info.ffmpeg.license,
                })
              : info.ffmpeg_problem && said(info.ffmpeg_problem)}
          </p>
        </Found>
        <Found words="ffmpeg folder library dll">
          <PathPicker
            label={t("Another version")}
            choice="folder"
            value={s.ffmpeg_dir ?? ""}
            empty={t("Use the included version")}
            hint={t("A folder with the DLL files of FFmpeg 9. Takes effect after a restart.")}
            onChange={(ffmpeg_dir) => set({ ffmpeg_dir })}
          />
          {s.ffmpeg_dir !== null && (
            <Button kind="quiet" onClick={() => set({ ffmpeg_dir: null })}>
              {t("Use the included version")}
            </Button>
          )}
        </Found>
        <SettingToggle
          label={t("Use an installed FFmpeg if the included one is missing")}
          words="path ffmpeg"
          hint={t("Looks in the folders of the PATH variable. Takes effect after a restart.")}
          checked={s.allow_path_ffmpeg}
          onChange={(allow_path_ffmpeg) => set({ allow_path_ffmpeg })}
        />
      </Group>
    </>
  );
}

