import { Camera, FolderOpen, Pause, Play, Settings } from "lucide-react";
import * as commands from "../bindings/commands";
import { Button, IconButton } from "../components/Button";
import { cx } from "../lib/cx";
import { duration } from "../lib/format";
import { togglePause, toggleRecording, toggleStreaming } from "../state/actions";
import { useApp } from "../state/app";
import { attempt } from "../state/notices";
import { useStatus } from "../state/status";
import { openDialog } from "../state/view";

/** Starts and stops recording and streaming: two plates split like the logo. */
export function Transport() {
  const recorder = useStatus((s) => s?.recorder);
  const streamer = useStatus((s) => s?.streamer);
  const problem = useApp((a) => a.app.ffmpeg_problem);
  const recording = recorder?.phase ?? "idle";
  const streaming = streamer?.phase ?? "idle";
  const recordText = {
    idle: "Record",
    starting: "Starting",
    recording: "Stop",
    paused: "Stop",
    finishing: "Saving",
  }[recording];
  const streamText = {
    idle: "Go live",
    connecting: "Cancel",
    live: "End stream",
    reconnecting: "End stream",
    stopping: "Ending",
  }[streaming];
  const recordingNow = recording === "recording" || recording === "paused";
  const recordTime = recorder?.recording && recordingNow && duration(recorder.recording.output.duration_ms);
  const streamTime =
    streaming === "connecting"
      ? "Connecting"
      : streaming === "reconnecting"
        ? "Reconnecting"
        : streaming === "live" && streamer?.stream
          ? duration(streamer.stream.output.duration_ms)
          : null;
  return (
    <section className="transport" aria-label="Recording and streaming">
      <div className="plates">
        <button
          type="button"
          className={cx("plate plate-record", recordingNow && "plate-on", recording === "paused" && "plate-hold")}
          disabled={!!problem || recording === "starting" || recording === "finishing"}
          aria-label={
            recordingNow ? `Stop recording, ${recordTime || "just started"}` : `${recordText} video`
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
          <p>{problem}</p>
          <Button onClick={() => openDialog({ type: "settings", page: "advanced" })}>
            Open settings
          </Button>
        </div>
      ) : (
        <div className="transport-row">
          <Button
            icon={recording === "paused" ? Play : Pause}
            disabled={!recordingNow}
            onClick={() => void togglePause()}
          >
            {recording === "paused" ? "Resume" : "Pause"}
          </Button>
          <span className="spacer" />
          <IconButton
            icon={Camera}
            label="Take a screenshot"
            onClick={() => void attempt(commands.takeScreenshot())}
          />
          <IconButton
            icon={FolderOpen}
            label="Open recordings folder"
            onClick={() => void attempt(commands.openRecordingsFolder())}
          />
          <IconButton
            icon={Settings}
            label="Settings"
            keys="Ctrl+Comma"
            onClick={() => openDialog({ type: "settings", page: "general" })}
          />
        </div>
      )}
    </section>
  );
}
