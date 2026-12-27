import { Ellipsis, FolderOpen, Scissors } from "lucide-react";
import type { RecordingEntry } from "../bindings/RecordingEntry";
import * as commands from "../bindings/commands";
import { Button, IconButton } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Jobs } from "../components/Jobs";
import { MenuIconButton, openContextMenu } from "../components/Menu";
import { cx } from "../lib/cx";
import { bytes, count, dateTime, duration, fileName, size } from "../lib/format";
import { said, t } from "../lib/text";
import { recordingMenu } from "../panels/Session";
import { useApp } from "../state/app";
import { useLoaded } from "../state/loaded";
import { attempt } from "../state/notices";
import { openDialog } from "../state/view";

function state(entry: RecordingEntry, missing: boolean): { text: string; bad: boolean } | null {
  const note = entry.note && said(entry.note);
  if (missing) return { text: t("The file was moved or deleted."), bad: true };
  switch (entry.state) {
    case "recording":
      return { text: t("Recording now"), bad: false };
    case "interrupted":
      return { text: note ?? t("Interrupted. Repair it if it does not play correctly."), bad: true };
    case "failed":
      return { text: note ?? t("Incomplete"), bad: true };
    case "complete":
      return note ? { text: note, bad: false } : null;
  }
}

export function RecordingsDialog({ onClose }: { onClose: () => void }) {
  const entries = useApp((a) => a.library.entries);
  const missing = useLoaded(commands.missingRecordings, entries).value ?? [];
  return (
    <Dialog
      title={t("Recordings")}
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
              {t("Clear missing files from the list")}
            </Button>
          )}
          <Button icon={FolderOpen} onClick={() => void attempt(commands.openRecordingsFolder())}>
            {t("Open folder")}
          </Button>
        </>
      }
    >
      {entries.length === 0 ? (
        <div className="empty">
          <p>{t("Your recordings appear here when you have made the first one.")}</p>
        </div>
      ) : (
        <ul className="recordings">
          {entries.map((entry) => {
            const lost = missing.includes(entry.id);
            const note = state(entry, lost);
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
                  <Jobs recording={entry.id} />
                </div>
                <Button
                  disabled={!playable}
                  onClick={() => void attempt(commands.openRecording(entry.id))}
                >
                  {t("Play")}
                </Button>
                <IconButton
                  icon={Scissors}
                  label={t("Create a clip|button")}
                  disabled={!playable}
                  onClick={() => openDialog({ type: "clip", recording: entry.id })}
                />
                <MenuIconButton
                  icon={Ellipsis}
                  label={t("More for {name}", { name: fileName(entry.path) })}
                  menuLabel={t("Recording")}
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
