/** Small windows with one question or a few facts. */
import { useRef, useState } from "react";
import * as commands from "../bindings/commands";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Logo } from "../components/Logo";
import { Field, TextInput } from "../components/fields";
import { duration } from "../lib/format";
import { shownCombo } from "../lib/keys";
import { SHORTCUTS } from "../lib/shortcuts";
import { hotkeyActions, sameAction } from "../lib/hotkeys";
import { t } from "../lib/text";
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
            {t("Cancel")}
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
          <Button onClick={onClose}>{t("Cancel")}</Button>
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
        <Field label={t("Name")} stacked error={error}>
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
      <Dialog title={t("Closing")} className="dialog-small" onClose={onClose} locked>
        <p role="status">
          {recording ? t("Completing your recording. This can take a moment.") : t("Saving your work.")}
        </p>
      </Dialog>
    );
  }
  const work = [
    recording &&
      (time === undefined
        ? t("A recording is running.")
        : t("A recording is running ({time}).", { time: duration(time) })),
    streaming && t("You are live."),
    jobs === 1 && t("A new file is being created."),
    jobs > 1 && t("{jobs} new files are being created.", { jobs }),
  ].filter(Boolean);
  const effects = [
    streaming && t("the stream ends"),
    recording && t("the recording is completed and saved"),
    jobs === 1 && t("the new file is not completed"),
    jobs > 1 && t("the new files are not completed"),
  ].filter(Boolean);
  return (
    <Dialog
      alert
      title={t("Close Recadra?")}
      className="dialog-small"
      onClose={onClose}
      footer={
        <>
          <Button data-autofocus onClick={onClose}>
            {t("Keep it open")}
          </Button>
          <Button
            kind="danger"
            onClick={() => {
              setEnding(true);
              void commands.quit().catch(() => setEnding(false));
            }}
          >
            {recording ? t("Save and close") : t("Close")}
          </Button>
        </>
      }
    >
      <p>{work.join(" ")}</p>
      {effects.length > 0 && (
        <p>{t("If you close now, {effects}.", { effects: effects.join(t(", and ")) })}</p>
      )}
    </Dialog>
  );
}

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  const hotkeys = useApp((a) => a.settings.hotkeys);
  const collection = useApp((a) => a.scenes.collection);
  const actions = hotkeyActions(collection).flatMap((g) => g.actions);
  const own = hotkeys.flatMap(({ action, keys, scope }) => {
    const label = actions.find((a) => sameAction(a.action, action))?.label;
    if (!label) return [];
    return [
      {
        keys: shownCombo(keys),
        text: scope === "global" ? t("{label} (in all programs)", { label }) : label,
      },
    ];
  });
  const table = (rows: { keys: string; text: string }[]) => (
    <dl className="shortcuts">
      {rows.map(({ keys, text }) => (
        <div key={keys + text}>
          <dt>
            <kbd>{keys}</kbd>
          </dt>
          <dd>{text}</dd>
        </div>
      ))}
    </dl>
  );
  return (
    <Dialog title={t("Keyboard shortcuts")} className="dialog-shortcuts" onClose={onClose}>
      {SHORTCUTS.map(({ title, rows }) => (
        <section key={title} aria-label={t(title)}>
          <h3>{t(title)}</h3>
          {table(
            rows.map(({ keys, text }) => ({
              keys: typeof keys === "string" ? shownCombo(keys) : t(keys.how),
              text: t(text),
            })),
          )}
        </section>
      ))}
      <section aria-label={t("Your hotkeys")}>
        <h3>{t("Your hotkeys")}</h3>
        {own.length > 0 ? (
          table(own)
        ) : (
          <p className="form-note">{t("Set them in Settings > Hotkeys.")}</p>
        )}
      </section>
    </Dialog>
  );
}

export function AboutDialog({ onClose }: { onClose: () => void }) {
  const { version, portable, ffmpeg } = useApp((a) => a.app);
  return (
    <Dialog title={t("About Recadra")} className="dialog-small" onClose={onClose}>
      <div className="about">
        <Logo size={44} />
        <div>
          <p>
            <strong>Recadra {version}</strong>
            {portable && ` (${t("portable")})`}
          </p>
          <p>{t("Records and streams what happens on your computer.")}</p>
        </div>
      </div>
      <p className="form-note">
        {t("Nothing is sent anywhere unless you start a stream or show a web page. There are no accounts and no usage statistics.")}
      </p>
      <p className="form-note">
        {t("Recadra is free software under the MIT License. New versions, help and the source code are at github.com/armanan2323/recadra.")}
      </p>
      {ffmpeg && (
        <p className="form-note">
          {t(
            "Uses FFmpeg {version} under the {license}. The licenses of all included components are in the folder “licenses” next to the program.",
            { version: ffmpeg.version, license: ffmpeg.license },
          )}
        </p>
      )}
    </Dialog>
  );
}
