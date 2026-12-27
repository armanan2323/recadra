/** Controls for choosing a device, window or file. */
import { FolderOpen, RefreshCw } from "lucide-react";
import type { AudioFlow } from "../bindings/AudioFlow";
import type { DisplayInfo } from "../bindings/DisplayInfo";
import type { FileChoice } from "../bindings/FileChoice";
import type { WindowInfo } from "../bindings/WindowInfo";
import type { WindowTarget } from "../bindings/WindowTarget";
import * as commands from "../bindings/commands";
import { Button, IconButton } from "../components/Button";
import { Field, type Option, Select } from "../components/fields";
import { fileName, size } from "../lib/format";
import { said, t } from "../lib/text";
import { useApp } from "../state/app";
import { type Loaded, useLoaded } from "../state/loaded";
import { showError } from "../state/notices";

export const displayLabel = ({ name, primary, ...display }: DisplayInfo): string =>
  primary
    ? t("{name} ({size}, primary)", { name: said(name), size: size(display) })
    : `${said(name)} (${size(display)})`;

/** A device from a list that can be read again. */
export function DevicePicker<T>({
  label,
  hint,
  list,
  value,
  savedName,
  toOption,
  onChange,
  none,
}: {
  label: string;
  hint?: string;
  list: Loaded<T[]>;
  /** Id of the chosen device, or an empty text. */
  value: string;
  /** Name of the chosen device, for the time when it is not connected. */
  savedName: string;
  toOption: (entry: T) => Option<string>;
  onChange: (entry: T | null) => void;
  /** Label of the first entry that stands for no certain device. */
  none: string;
}) {
  const entries = list.value ?? [];
  const options = entries.map(toOption);
  const known = value === "" || options.some((o) => o.value === value);
  const saved = savedName ? said(savedName) : t("Unknown device");
  return (
    <Field label={label} hint={hint} error={list.error}>
      <span className="with-button">
        <Select
          value={value}
          options={[
            { value: "", label: none },
            ...(known
              ? []
              : [{ value, label: list.loading ? saved : t("{name} (not found)", { name: saved }) }]),
            ...options,
          ]}
          onChange={(id) => {
            const index = options.findIndex((o) => o.value === id);
            if (id === "") onChange(null);
            else if (entries[index] !== undefined) onChange(entries[index]);
          }}
        />
        <IconButton icon={RefreshCw} label={t("Read the list again")} onClick={list.reload} />
      </span>
    </Field>
  );
}

export function AudioDevicePicker({
  flow,
  value,
  savedName,
  onChange,
  none = t("Default device of Windows"),
  label = t("Device"),
  hint,
}: {
  flow: AudioFlow;
  value: string | null;
  savedName: string;
  onChange: (id: string | null, name: string) => void;
  none?: string;
  label?: string;
  hint?: string;
}) {
  const changes = useApp((a) => a.deviceChanges);
  const list = useLoaded(flow === "input" ? inputs : outputs, changes);
  return (
    <DevicePicker
      label={label}
      hint={hint}
      list={list}
      value={value ?? ""}
      savedName={savedName}
      none={none}
      toOption={(d) => ({ value: d.id, label: said(d.name) })}
      onChange={(device) => onChange(device?.id ?? null, device?.name ?? "")}
    />
  );
}

const inputs = () => commands.audioDevices("input");
const outputs = () => commands.audioDevices("output");

/** Windows have no lasting id, so their description stands for them. */
const keyOf = (target: WindowTarget) => JSON.stringify([target.exe, target.class, target.title]);

const windowLabel = (w: WindowInfo) => {
  const title = w.target.title || t("Window without a title");
  const notes = [w.target.exe, w.minimized ? t("minimized") : size(w.size)];
  return `${title} (${notes.join(", ")})`;
};

export function WindowPicker({
  value,
  onChange,
}: {
  value: WindowTarget | null;
  onChange: (target: WindowTarget | null) => void;
}) {
  const list = useLoaded(commands.windows);
  return (
    <DevicePicker
      label={t("Window")}
      list={list}
      value={value ? keyOf(value) : ""}
      savedName={value ? `${value.title} (${value.exe})` : ""}
      none={t("Choose a window")}
      toOption={(w) => ({ value: keyOf(w.target), label: windowLabel(w) })}
      onChange={(w) => onChange(w?.target ?? null)}
    />
  );
}

/** Shows a file or folder and lets the user choose another one. */
export function PathPicker({
  label,
  choice,
  value,
  empty,
  hint,
  error,
  onChange,
}: {
  label: string;
  choice: FileChoice;
  value: string;
  empty: string;
  hint?: string;
  error?: string | null;
  onChange: (path: string) => void;
}) {
  const choose = async () => {
    try {
      const path = await commands.chooseFile(choice);
      if (path !== null) onChange(path);
    } catch (problem) {
      showError(problem);
    }
  };
  return (
    <Field label={label} hint={hint} error={error}>
      <span className="path">
        <span className="path-name clip" data-tip={value || undefined}>
          {value ? (choice === "folder" ? value : fileName(value)) : empty}
        </span>
        <Button icon={FolderOpen} onClick={() => void choose()}>
          {value ? t("Change") : t("Choose")}
        </Button>
      </span>
    </Field>
  );
}
