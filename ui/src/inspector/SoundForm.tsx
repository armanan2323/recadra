import type { AudioSettings } from "../bindings/AudioSettings";
import type { MonitorMode } from "../bindings/MonitorMode";
import type { Source } from "../bindings/Source";
import * as commands from "../bindings/commands";
import { Field, Select, SliderField, Toggle } from "../components/fields";
import { MAX_DB } from "../lib/fader";
import { type Plain, t } from "../lib/text";
import { requireMonitorDevice } from "../panels/Mixer";
import { useApp } from "../state/app";
import { useLive } from "../state/live";
import { useStatus } from "../state/status";

const MONITOR: Record<MonitorMode, Plain> = {
  off: "Off",
  monitor_only: "Only hear it, do not record",
  monitor_and_output: "Hear and record it",
};

/** Check boxes for the six tracks. */
export function TrackBoxes({
  value,
  onChange,
  names,
  label,
}: {
  value: number;
  onChange: (tracks: number) => void;
  names: string[];
  label: string;
}) {
  return (
    <span role="group" aria-label={label} className="tracks">
      {names.map((name, n) => (
        <label key={n} data-tip={name}>
          <input
            type="checkbox"
            aria-label={name}
            checked={((value >> n) & 1) === 1}
            onChange={() => onChange(value ^ (1 << n))}
          />
          <span aria-hidden>{n + 1}</span>
        </label>
      ))}
    </span>
  );
}

export function SoundForm({ source }: { source: Source }) {
  const names = useApp((a) => a.profile.profile.audio.track_names);
  const blocked = useStatus(
    (s) => s?.engine.audio.find((a) => a.source === source.id)?.monitor_blocked ?? false,
  );
  const [audio, change] = useLive<AudioSettings>(source.audio, (value) =>
    commands.edit({ type: "set_audio", source: source.id, audio: value }),
  );
  return (
    <>
      <SliderField
        label={t("Volume")}
        unit="dB"
        value={Math.max(-60, audio.volume_db)}
        onChange={(volume_db) => change({ ...audio, volume_db: volume_db <= -60 ? -100 : volume_db })}
        min={-60}
        max={MAX_DB}
        step={0.5}
        resetTo={0}
      />
      <Toggle label={t("Mute")} checked={audio.muted} onChange={(muted) => change({ ...audio, muted })} />
      <SliderField
        label={t("Balance")}
        unit="%"
        factor={100}
        value={audio.balance}
        onChange={(balance) => change({ ...audio, balance })}
        min={-1}
        max={1}
        step={0.01}
        resetTo={0}
        hint={t("Negative values are further left.")}
      />
      <Toggle
        label={t("Mix to mono")}
        hint={t("Puts a voice from one side into the middle.")}
        checked={audio.mono}
        onChange={(mono) => change({ ...audio, mono })}
      />
      <SliderField
        label={t("Delay")}
        unit="ms"
        value={audio.sync_offset_ms}
        onChange={(sync_offset_ms) => change({ ...audio, sync_offset_ms: Math.round(sync_offset_ms) })}
        min={-500}
        max={2000}
        step={1}
        resetTo={0}
        hint={t("Moves the sound to match the picture. Negative values play it earlier.")}
      />
      <Field
        label={t("Monitoring")}
        hint={
          blocked
            ? t("Paused, because this source records the device that plays the sound. That would cause an echo.")
            : t("Lets you hear this source. Use headphones when a microphone is on.")
        }
      >
        <Select
          value={audio.monitor}
          options={(Object.keys(MONITOR) as MonitorMode[]).map((value) => ({
            value,
            label: t(MONITOR[value]),
          }))}
          onChange={(monitor) => {
            if (monitor === "off") change({ ...audio, monitor });
            else void requireMonitorDevice().then((yes) => yes && change({ ...audio, monitor }));
          }}
        />
      </Field>
      <Field
        label={t("Tracks")}
        hint={
          audio.tracks === 0
            ? t("Without a track, this source is not recorded or streamed.")
            : t("Tracks of a recording can be edited separately. A stream uses one of them.")
        }
      >
        <TrackBoxes
          label={t("Tracks")}
          names={names}
          value={audio.tracks}
          onChange={(tracks) => change({ ...audio, tracks })}
        />
      </Field>
    </>
  );
}
