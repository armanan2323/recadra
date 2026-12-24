import { Ellipsis, FolderOpen, X } from "lucide-react";
import type { JobInfo } from "../bindings/JobInfo";
import type { RecordingEntry } from "../bindings/RecordingEntry";
import * as commands from "../bindings/commands";
import { Button, IconButton } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { MenuIconButton, openContextMenu } from "../components/Menu";
import { cx } from "../lib/cx";
import { bytes, count, dateTime, duration, fileName, percent, size } from "../lib/format";
import { recordingMenu } from "../panels/Session";
import { useApp } from "../state/app";
import { useLoaded } from "../state/loaded";
import { attempt } from "../state/notices";
import { useStatus } from "../state/status";

function state(entry: RecordingEntry, missing: boolean): { text: string; bad: boolean } | null {
  if (missing) return { text: "The file was moved or deleted.", bad: true };
  switch (entry.state) {
    case "recording":
      return { text: "Recording now", bad: false };
    case "interrupted":
      return { text: entry.note ?? "Interrupted. Repair it if it does not play correctly.", bad: true };
    case "failed":
      return { text: entry.note ?? "Incomplete", bad: true };
    case "complete":
      return entry.note ? { text: entry.note, bad: false } : null;
  }
}

function Job({ job }: { job: JobInfo }) {
  const progress = job.state.state === "running" ? job.state.progress : 1;
  const text = job.kind === "convert" ? "Converting to MP4" : "Repairing";
  return (
    <div className="job">
      <span>
        {text}
        {progress !== null && ` ${percent(progress * 100)}`}
      </span>
      <progress max={1} value={progress ?? undefined} aria-label={text} />
      <IconButton icon={X} size={14} label="Cancel" onClick={() => void attempt(commands.cancelJob(job.id))} />
    </div>
  );
}

export function RecordingsDialog({ onClose }: { onClose: () => void }) {
  const entries = useApp((a) => a.library.entries);
  const jobs = useStatus((s) => s?.jobs);
  const missing = useLoaded(commands.missingRecordings, entries).value ?? [];
  return (
    <Dialog
      title="Recordings"
      className="dialog-recordings"
      onClose={onClose}
      footer={
        <>
          <p className="dialog-status">{count(entries.length, "recording")}</p>
          {missing.length > 0 && (
            <Button
              onClick={() =>
                missing.forEach((id) => void attempt(commands.forgetRecording(id)))
              }
            >
              Clear missing files from the list
            </Button>
          )}
          <Button icon={FolderOpen} onClick={() => void attempt(commands.openRecordingsFolder())}>
            Open folder
          </Button>
        </>
      }
    >
      {entries.length === 0 ? (
        <div className="empty">
          <p>Your recordings appear here when you have made the first one.</p>
        </div>
      ) : (
        <ul className="recordings">
          {entries.map((entry) => {
            const lost = missing.includes(entry.id);
            const note = state(entry, lost);
            const job = jobs?.find((j) => j.recording === entry.id);
            const playable = !lost && entry.state !== "recording";
            return (
              <li
                key={entry.id}
                className={cx(lost && "recording-lost")}
                onContextMenu={(e) =>
                  openContextMenu(e, fileName(entry.path), recordingMenu(entry, lost))
                }
              >
                <div className="recording-text">
                  <p className="recording-name clip" data-tip={entry.path}>
                    {fileName(entry.path)}
                  </p>
                  <p className="field-note">
                    {dateTime(entry.started_at)}, {duration(entry.duration_ms)}, {bytes(entry.size_bytes)},{" "}
                    {size(entry.video.size)} {entry.video.codec}
                  </p>
                  {note && <p className={cx("field-note", note.bad && "field-error")}>{note.text}</p>}
                  {job && <Job job={job} />}
                </div>
                <Button
                  disabled={!playable}
                  onClick={() => void attempt(commands.openRecording(entry.id))}
                >
                  Play
                </Button>
                <MenuIconButton
                  icon={Ellipsis}
                  label={`More for ${fileName(entry.path)}`}
                  menuLabel="Recording"
                  align="end"
                  entries={() => recordingMenu(entry, lost)}
                />
              </li>
            );
          })}
        </ul>
      )}
    </Dialog>
  );
}
