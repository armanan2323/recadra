import { Ellipsis, HeadphoneOff, Headphones, Plus, Volume2, VolumeX } from "lucide-react";
import { useCallback } from "react";
import type { AudioSettings } from "../bindings/AudioSettings";
import type { Source } from "../bindings/Source";
import * as commands from "../bindings/commands";
import { Button, IconButton } from "../components/Button";
import { MenuIconButton, openContextMenu } from "../components/Menu";
import { Meter, type PickLevels } from "../components/Meter";
import { NumberInput } from "../components/fields";
import { cx } from "../lib/cx";
import { faderPosition, faderVolume, MAX_DB, SILENT_DB } from "../lib/fader";
import { decibels } from "../lib/format";
import { globalAudioMenu, heardSources, itemMenu } from "../lib/menus";
import { t } from "../lib/text";
import { updateSettings } from "../state/actions";
import { app, useApp } from "../state/app";
import { useLive } from "../state/live";
import { useStatus } from "../state/status";
import { confirm, inspect, openDialog, useView } from "../state/view";
import { SourceProblem } from "./SourcesPanel";

/** Place of a source in the current scene, or none if it is active in all scenes. */
function itemOf(source: Source) {
  const { collection } = app().scenes;
  if (collection.global_audio.includes(source.id)) return null;
  const scene = collection.scenes.find((s) => s.id === collection.current_scene);
  return scene?.items.find((i) => i.source_id === source.id) ?? null;
}

/** Monitoring needs a playback device, and headphones avoid an echo. */
export async function requireMonitorDevice(): Promise<boolean> {
  if (app().settings.monitor_device_id !== null) return true;
  const yes = await confirm({
    title: t("Turn on monitoring?"),
    message:
      t("You will hear this source through the default playback device of Windows. Use headphones, or a microphone picks up the sound again. You can choose another device in Settings > Audio."),
    action: t("Turn on monitoring"),
  });
  return yes && (await updateSettings({ monitor_device_id: "", monitor_device_name: "" }));
}

function Strip({ source }: { source: Source }) {
  const [audio, setAudio] = useLive<AudioSettings>(source.audio, (value) =>
    commands.edit({ type: "set_audio", source: source.id, audio: value }),
  );
  const isSelected = useView((v) => v.selection?.source === source.id);
  const blocked = useStatus(
    (s) => s?.engine.audio.find((a) => a.source === source.id)?.monitor_blocked ?? false,
  );
  const pick = useCallback<PickLevels>(
    (report) => report.sources.find((s) => s.source === source.id),
    [source.id],
  );
  const target = { source: source.id, item: itemOf(source)?.id ?? null };
  const entries = () => {
    const item = itemOf(source);
    return item ? itemMenu(item, source) : globalAudioMenu(source);
  };
  const monitored = audio.monitor !== "off";
  const monitorTip = blocked
    ? t("Not monitored, because this source records the same device")
    : monitored
      ? t("Stop monitoring")
      : t("Monitor this source");
  return (
    <div
      role="group"
      aria-label={source.name}
      className={cx("strip", isSelected && "strip-selected", audio.muted && "strip-muted")}
      onContextMenu={(e) => openContextMenu(e, source.name, entries())}
    >
      <div className="strip-head">
        <button
          type="button"
          className="strip-name clip"
          data-tip={source.name}
          onClick={() => inspect(target, "sound")}
        >
          {source.name}
        </button>
        <SourceProblem source={source.id} />
      </div>
      <div className="strip-body">
        <input
          type="range"
          className="fader"
          aria-label={t("Volume of {name}", { name: source.name })}
          aria-valuetext={decibels(audio.volume_db)}
          min={0}
          max={1000}
          step={1}
          value={Math.round(faderPosition(audio.volume_db) * 1000)}
          style={{ "--filled": `${faderPosition(audio.volume_db) * 100}%` }}
          onChange={(e) => setAudio({ ...audio, volume_db: faderVolume(Number(e.target.value) / 1000) })}
          onKeyDown={(e) => {
            // The keys move by half a decibel instead of a part of the way.
            const step = { ArrowUp: 0.5, ArrowDown: -0.5, PageUp: 3, PageDown: -3 }[e.key];
            if (step === undefined) return;
            e.preventDefault();
            const volume_db = Math.min(MAX_DB, Math.max(SILENT_DB, audio.volume_db + step));
            setAudio({ ...audio, volume_db });
          }}
          onDoubleClick={() => setAudio({ ...audio, volume_db: 0 })}
        />
        <Meter label={t("Level of {name}", { name: source.name })} pick={pick} scale />
      </div>
      <NumberInput
        className="strip-volume"
        label={t("Volume of {name} in decibels", { name: source.name })}
        value={audio.volume_db}
        onChange={(volume_db) => setAudio({ ...audio, volume_db })}
        min={SILENT_DB}
        max={MAX_DB}
        step={0.5}
        digits={1}
        unit="dB"
      />
      <div className="strip-buttons">
        <IconButton
          icon={audio.muted ? VolumeX : Volume2}
          label={audio.muted ? t("Unmute") : t("Mute")}
          className={cx(audio.muted && "is-muted")}
          onClick={() => setAudio({ ...audio, muted: !audio.muted })}
        />
        <IconButton
          icon={blocked ? HeadphoneOff : Headphones}
          label={monitorTip}
          className={cx(monitored && (blocked ? "is-blocked" : "is-on"))}
          onClick={() => {
            if (monitored) setAudio({ ...audio, monitor: "off" });
            else
              void requireMonitorDevice().then(
                (yes) => yes && setAudio({ ...audio, monitor: "monitor_and_output" }),
              );
          }}
        />
        <MenuIconButton
          icon={Ellipsis}
          label={t("More")}
          menuLabel={source.name}
          align="end"
          entries={entries}
        />
      </div>
    </div>
  );
}

export function Mixer() {
  useApp((a) => a.scenes);
  const sources = heardSources();
  return (
    <section className="panel mixer" aria-label={t("Audio mixer")}>
      <header className="panel-head">
        <h2>{t("Audio mixer")}</h2>
        <IconButton icon={Plus} label={t("Add sound")} onClick={() => openDialog({ type: "add_source" })} />
      </header>
      {sources.length === 0 ? (
        <div className="empty">
          <p>{t("No sound yet. Add desktop audio or a microphone to record and hear it.")}</p>
          <Button onClick={() => openDialog({ type: "add_source" })}>{t("Add sound")}</Button>
        </div>
      ) : (
        <div className="strips">
          {sources.map((source) => (
            <Strip key={source.id} source={source} />
          ))}
        </div>
      )}
    </section>
  );
}
