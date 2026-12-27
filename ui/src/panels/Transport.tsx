import { Camera, FolderOpen, History, Pause, Play, Settings } from "lucide-react";
import * as commands from "../bindings/commands";
import { Button, IconButton } from "../components/Button";
import { Toggle } from "../components/fields";
import { cx } from "../lib/cx";
import { duration, seconds } from "../lib/format";
import { shownCombo } from "../lib/keys";
import { rich, said, t } from "../lib/text";
import {
  saveReplay,
  togglePause,
  toggleRecording,
  toggleReplay,
  toggleStreaming,
} from "../state/actions";
import { useApp } from "../state/app";
import { attempt } from "../state/notices";
import { useStatus } from "../state/status";
import { openDialog } from "../state/view";

/** Says how a replay can be saved while a game covers the window. */
function ReplayKey() {
  const hotkeys = useApp((a) => a.settings.hotkeys);
  const problems = useApp((a) => a.hotkeys);
  const own = hotkeys.filter(
    ({ action }, index) => action.type === "save_replay" && !problems.some((p) => p.index === index),
  );
  const key = own.find((b) => b.scope === "global") ?? own[0];
  if (key) {
    const keys = <kbd>{shownCombo(key.keys)}</kbd>;
    return (
      <p className="replay-key">
        <span>
          {key.scope === "global"
            ? rich("{keys} saves it in every program.", { keys })
            : rich("{keys} saves it while this window is in front.", { keys })}
        </span>
      </p>
    );
  }
  return (
    <p className="replay-key">
      <span>{t("Saving in a game needs a key.")}</span>
      <Button kind="quiet" onClick={() => openDialog({ type: "settings", page: "hotkeys" })}>
        {t("Set a key")}
      </Button>
    </p>
  );
}

/** Keeps the last seconds, so that something can still be saved after it has happened. */
function Replay() {
  const replay = useStatus((s) => s?.replay);
  const wanted = useApp((a) => a.profile.profile.recording.replay_seconds);
  const phase = replay?.phase ?? "off";
  const on = phase === "on";
  // A replay begins with a complete picture, so that it is often a little longer.
  const kept = on ? Math.min(Math.floor((replay?.length_ms ?? 0) / 1000), wanted) : 0;
  return (
    <div className="replay">
      <div
        data-tip={t("Keeps the last {time} in memory, so that you can save them afterwards", {
          time: seconds(wanted),
        })}
      >
        <Toggle
          label={t("Replay")}
          checked={on || phase === "starting"}
          disabled={!on && phase !== "off"}
          onChange={() => void toggleReplay()}
        />
      </div>
      <Button
        icon={History}
        disabled={kept < 1 || replay?.saving}
        onClick={() => void saveReplay()}
      >
        {replay?.saving ? t("Saving") : t("Save last {time}", { time: seconds(kept || wanted) })}
      </Button>
      {on && <ReplayKey />}
    </div>
  );
}

/** Starts and stops recording and streaming: two plates split like the logo. */
export function Transport() {
  const recorder = useStatus((s) => s?.recorder);
  const streamer = useStatus((s) => s?.streamer);
  const problem = useApp((a) => a.app.ffmpeg_problem);
  const recording = recorder?.phase ?? "idle";
  const streaming = streamer?.phase ?? "idle";
  const recordText = {
    idle: t("Record"),
    starting: t("Starting"),
    recording: t("Stop"),
    paused: t("Stop"),
    finishing: t("Saving"),
  }[recording];
  const streamText = {
    idle: t("Go live|plate"),
    connecting: t("Cancel"),
    live: t("End stream|plate"),
    reconnecting: t("End stream|plate"),
    stopping: t("Ending"),
  }[streaming];
  const recordingNow = recording === "recording" || recording === "paused";
  const recordTime = recorder?.recording && recordingNow && duration(recorder.recording.output.duration_ms);
  const streamTime =
    streaming === "connecting"
      ? t("Connecting")
      : streaming === "reconnecting"
        ? t("Reconnecting")
        : streaming === "live" && streamer?.stream
          ? duration(streamer.stream.output.duration_ms)
          : null;
  return (
    <section className="transport" aria-label={t("Recording and streaming")}>
      <div className="plates">
        <button
          type="button"
          className={cx("plate plate-record", recordingNow && "plate-on", recording === "paused" && "plate-hold")}
          disabled={!!problem || recording === "starting" || recording === "finishing"}
          aria-label={
            recordTime
              ? t("Stop recording, {time}", { time: recordTime })
              : recordingNow
                ? t("Stop recording")
                : recording === "idle"
                  ? t("Record video")
                  : recordText
          }
          onClick={() => void toggleRecording()}
        >
          <span className={recordingNow ? "plate-mark plate-stop" : "plate-mark"} aria-hidden />
          <span className="plate-text">
            {recordText}
            {recordTime && <time>{recordTime}</time>}
          </span>
        </button>
        <button
          type="button"
          className={cx(
            "plate plate-stream",
            streaming === "live" && "plate-on",
            (streaming === "connecting" || streaming === "reconnecting") && "plate-hold",
          )}
          disabled={!!problem || streaming === "stopping"}
          onClick={() => void toggleStreaming()}
        >
          <span className="plate-text">
            {streamText}
            {streamTime && <time>{streamTime}</time>}
          </span>
        </button>
      </div>
      {problem ? (
        <div className="problem" role="alert">
          <p>{said(problem)}</p>
          <Button onClick={() => openDialog({ type: "settings", page: "advanced" })}>
            {t("Open settings")}
          </Button>
        </div>
      ) : (
        <>
          <div className="transport-row">
            <Button
              icon={recording === "paused" ? Play : Pause}
              disabled={!recordingNow}
              onClick={() => void togglePause()}
            >
              {recording === "paused" ? t("Resume") : t("Pause")}
            </Button>
            <span className="spacer" />
            <IconButton
              icon={Camera}
              label={t("Take a screenshot")}
              onClick={() => void attempt(commands.takeScreenshot())}
            />
            <IconButton
              icon={FolderOpen}
              label={t("Open recordings folder")}
              onClick={() => void attempt(commands.openRecordingsFolder())}
            />
            <IconButton
              icon={Settings}
              label={t("Settings")}
              keys="Ctrl+Comma"
              onClick={() => openDialog({ type: "settings", page: "general" })}
            />
          </div>
          <Replay />
        </>
      )}
    </section>
  );
}
