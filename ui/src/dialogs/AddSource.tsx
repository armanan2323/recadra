import { useState } from "react";
import type { SourceKind } from "../bindings/SourceKind";
import type { SourceTypeId } from "../bindings/SourceTypeId";
import * as commands from "../bindings/commands";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Field, Segments, TextInput } from "../components/fields";
import { SourceForm } from "../inspector/SourceForm";
import { cx } from "../lib/cx";
import { fileName } from "../lib/format";
import { ADDABLE, SOURCE_TYPES, defaultKind } from "../lib/sources";
import { app, useApp } from "../state/app";
import { errorText } from "../state/notices";
import { inspect, select } from "../state/view";

/** Explains what is still missing before a source can be added. */
function missing(kind: SourceKind): string | null {
  switch (kind.type) {
    case "window":
      return kind.settings.target ? null : "Choose a window.";
    case "game":
      return kind.settings.mode === "specific_window" && !kind.settings.target
        ? "Choose a window."
        : null;
    case "camera":
      return kind.settings.device_id ? null : "Choose a camera.";
    case "image":
    case "media":
      return kind.settings.path ? null : "Choose a file.";
    default:
      return null;
  }
}

/** A name that says what the source shows. */
function suggestedName(kind: SourceKind): string {
  const { label } = SOURCE_TYPES[kind.type];
  switch (kind.type) {
    case "window":
      return kind.settings.target?.title.slice(0, 60) || label;
    case "camera":
      return kind.settings.device_name || label;
    case "image":
    case "media":
      return kind.settings.path ? fileName(kind.settings.path).replace(/\.[^.]+$/, "") : label;
    default:
      return label;
  }
}

export function AddSourceDialog({ onClose }: { onClose: () => void }) {
  const [type, setType] = useState<SourceTypeId>("display");
  const [kind, setKind] = useState<SourceKind>(() => defaultKind("display"));
  /** The name that the user has entered instead of the suggested one. */
  const [ownName, setOwnName] = useState<string | null>(null);
  const [everywhere, setEverywhere] = useState<"all" | "one">("all");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const collection = useApp((a) => a.scenes.collection);
  const info = SOURCE_TYPES[type];
  const name = ownName ?? suggestedName(kind);
  const problem = missing(kind);
  const scene = collection.scenes.find((s) => s.id === collection.current_scene);
  const placed = new Set([
    ...collection.global_audio,
    ...(scene?.items.map((i) => i.source_id) ?? []),
  ]);
  const others = collection.sources.filter((s) => s.type === type && !placed.has(s.id));

  const finish = async (work: Promise<{ source: string | null; item: string | null }>, open: boolean) => {
    setBusy(true);
    try {
      const { source, item } = await work;
      if (source) {
        // The settings of most sources are complete. Text and colors start with an example.
        if (open) inspect({ source, item });
        else select({ source, item });
      }
      onClose();
    } catch (failure) {
      setError(errorText(failure));
      setBusy(false);
    }
  };
  const add = () => {
    const current = app().scenes.collection.current_scene;
    const edit =
      info.audio && !info.video && everywhere === "all"
        ? commands.edit({ type: "add_global_audio", name, kind })
        : commands.edit({ type: "add_source", scene: current, name, kind });
    void finish(edit, false);
  };
  return (
    <Dialog
      title="Add source"
      className="dialog-add"
      onClose={onClose}
      footer={
        <>
          <p className={cx("dialog-status", !!error && "field-error")} role={error ? "alert" : undefined}>
            {error ?? problem ?? ""}
          </p>
          <Button onClick={onClose}>Cancel</Button>
          <Button kind="primary" disabled={!!problem || !name.trim() || busy} onClick={add}>
            Add source
          </Button>
        </>
      }
    >
      <div className="source-types" role="radiogroup" aria-label="Type of source">
        {ADDABLE.map((id) => {
          const { icon: Icon, label } = SOURCE_TYPES[id];
          return (
            <label key={id}>
              <input
                type="radio"
                name="source-type"
                checked={type === id}
                data-autofocus={type === id ? true : undefined}
                onChange={() => {
                  setType(id);
                  setKind(defaultKind(id));
                  setOwnName(null);
                  setError(null);
                }}
              />
              <Icon size={16} aria-hidden />
              <span>{label}</span>
            </label>
          );
        })}
      </div>
      <form
        className="form"
        aria-label={info.label}
        onSubmit={(e) => {
          e.preventDefault();
          if (!problem && !busy) add();
        }}
      >
        <p className="form-note">{info.description}</p>
        <SourceForm key={type} kind={kind} onChange={setKind} />
        <Field label="Name">
          <TextInput value={name} onChange={setOwnName} maxLength={120} />
        </Field>
        {info.audio && !info.video && (
          <Field label="Active in">
            <Segments
              label="Active in"
              value={everywhere}
              options={[
                { value: "all", label: "All scenes" },
                { value: "one", label: "This scene" },
              ]}
              onChange={setEverywhere}
            />
          </Field>
        )}
        {others.length > 0 && (
          <section className="reuse" aria-label="Sources of other scenes">
            <h3>Or show a source of another scene</h3>
            {others.map((source) => (
              <Button
                key={source.id}
                kind="quiet"
                icon={SOURCE_TYPES[source.type].icon}
                disabled={busy}
                onClick={() =>
                  void finish(
                    commands
                      .edit({ type: "place_source", scene: collection.current_scene, source: source.id })
                      .then((edited) => ({ source: source.id, item: edited.item })),
                    false,
                  )
                }
              >
                <span className="clip">{source.name}</span>
              </Button>
            ))}
          </section>
        )}
      </form>
    </Dialog>
  );
}

