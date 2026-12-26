/** Small windows with one question or a few facts. */
import { useRef, useState } from "react";
import * as commands from "../bindings/commands";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Logo } from "../components/Logo";
import { Field, TextInput } from "../components/fields";
import { count, duration } from "../lib/format";
import { shownCombo } from "../lib/keys";
import { SHORTCUTS } from "../lib/shortcuts";
import { hotkeyActions, sameAction } from "../lib/hotkeys";
import { useApp } from "../state/app";
import { errorText } from "../state/notices";
import { useStatus } from "../state/status";
import type { ConfirmOptions } from "../state/view";

export function ConfirmDialog({
  options,
  onAnswer,
}: {
  options: ConfirmOptions;
  onAnswer: (yes: boolean) => void;
}) {
  return (
    <Dialog
      alert
      title={options.title}
      className="dialog-small"
      onClose={() => onAnswer(false)}
      footer={
        <>
          <Button data-autofocus={options.danger} onClick={() => onAnswer(false)}>
            Cancel
          </Button>
          <Button
            kind={options.danger ? "danger" : "primary"}
            data-autofocus={options.danger ? undefined : true}
            onClick={() => onAnswer(true)}
          >
            {options.action}
          </Button>
        </>
      }
    >
      <p>{options.message}</p>
    </Dialog>
  );
}

export function NameDialog({
  title,
  action,
  value,
  submit,
  onClose,
}: {
  title: string;
  action: string;
  value: string;
  submit: (name: string) => Promise<unknown>;
  onClose: () => void;
}) {
  const [name, setName] = useState(value);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const save = async () => {
    setBusy(true);
    try {
      await submit(name.trim());
      onClose();
    } catch (problem) {
      setError(errorText(problem));
      setBusy(false);
      field.current?.focus();
    }
  };
  return (
    <Dialog
      title={title}
      className="dialog-small"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button kind="primary" disabled={!name.trim() || busy} onClick={() => void save()}>
            {action}
          </Button>
        </>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          if (name.trim() && !busy) void save();
        }}
      >
        <Field label="Name" stacked error={error}>
          <TextInput
            ref={field}
            value={name}
            data-autofocus
            maxLength={120}
            onFocus={(e) => e.target.select()}
            onChange={(text) => {
              setName(text);
              setError(null);
            }}
          />
        </Field>
      </form>
    </Dialog>
  );
}

/** Asks what should happen to work in progress when the window is closed. */
export function CloseDialog({ onClose }: { onClose: () => void }) {
  const status = useStatus((s) => s);
  const [ending, setEnding] = useState(false);
  const recording = !!status && status.recorder.phase !== "idle";
  const streaming = !!status && status.streamer.phase !== "idle";
  const jobs = status?.jobs.length ?? 0;
  const time = status?.recorder.recording?.output.duration_ms;
  if (ending) {
    return (
      <Dialog title="Closing" className="dialog-small" onClose={onClose} locked>
        <p role="status">
          {recording ? "Completing your recording. This can take a moment." : "Saving your work."}
        </p>
      </Dialog>
    );
  }
  const work = [
    recording && `A recording is running${time === undefined ? "" : ` (${duration(time)})`}.`,
    streaming && "You are live.",
    jobs > 0 && `${count(jobs, "new file is", "new files are")} being created.`,
  ].filter(Boolean);
  const effects = [
    streaming && "the stream ends",
    recording && "the recording is completed and saved",
    jobs > 0 && `the new ${jobs === 1 ? "file is" : "files are"} not completed`,
  ].filter(Boolean);
  return (
    <Dialog
      alert
      title="Close Recadra?"
      className="dialog-small"
      onClose={onClose}
      footer={
        <>
          <Button data-autofocus onClick={onClose}>
            Keep it open
          </Button>
          <Button
            kind="danger"
            onClick={() => {
              setEnding(true);
              void commands.quit().catch(() => setEnding(false));
            }}
          >
            {recording ? "Save and close" : "Close"}
          </Button>
        </>
      }
    >
      <p>{work.join(" ")}</p>
      {effects.length > 0 && <p>If you close now, {effects.join(", and ")}.</p>}
    </Dialog>
  );
}

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  const hotkeys = useApp((a) => a.settings.hotkeys);
  const collection = useApp((a) => a.scenes.collection);
  const actions = hotkeyActions(collection).flatMap((g) => g.actions);
  const own = hotkeys.flatMap(({ action, keys, scope }) => {
    const label = actions.find((a) => sameAction(a.action, action))?.label;
    return label ? [{ keys, text: scope === "global" ? `${label} (in all programs)` : label }] : [];
  });
  const table = (rows: { keys: string; text: string }[]) => (
    <dl className="shortcuts">
      {rows.map(({ keys, text }) => (
        <div key={keys + text}>
          <dt>
            <kbd>{keys.includes(" ") ? keys : shownCombo(keys)}</kbd>
          </dt>
          <dd>{text}</dd>
        </div>
      ))}
    </dl>
  );
  return (
    <Dialog title="Keyboard shortcuts" className="dialog-shortcuts" onClose={onClose}>
      {SHORTCUTS.map(({ title, rows }) => (
        <section key={title} aria-label={title}>
          <h3>{title}</h3>
          {table(rows)}
        </section>
      ))}
      <section aria-label="Your hotkeys">
        <h3>Your hotkeys</h3>
        {own.length > 0 ? table(own) : <p className="form-note">Set them in Settings &gt; Hotkeys.</p>}
      </section>
    </Dialog>
  );
}

export function AboutDialog({ onClose }: { onClose: () => void }) {
  const { version, portable, ffmpeg } = useApp((a) => a.app);
  return (
    <Dialog title="About Recadra" className="dialog-small" onClose={onClose}>
      <div className="about">
        <Logo size={44} />
        <div>
          <p>
            <strong>Recadra {version}</strong>
            {portable && " (portable)"}
          </p>
          <p>Records and streams what happens on your computer.</p>
        </div>
      </div>
      <p className="form-note">
        Nothing is sent anywhere unless you start a stream. There are no accounts and no usage
        statistics.
      </p>
      <p className="form-note">
        Recadra is free software under the MIT License. New versions, help and the source
        code are at github.com/armanan2323/recadra.
      </p>
      {ffmpeg && (
        <p className="form-note">
          Uses FFmpeg {ffmpeg.version} under the {ffmpeg.license}. The licenses of all included
          components are in the folder “licenses” next to the program.
        </p>
      )}
    </Dialog>
  );
}
