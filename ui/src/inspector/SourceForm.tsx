/** Settings of each type of source. The same forms are used for new and existing ones. */
import {
  AlignCenterVertical,
  AlignEndVertical,
  AlignStartVertical,
  Bold,
  Italic,
  Strikethrough,
  TextAlignCenter,
  TextAlignEnd,
  TextAlignStart,
  Underline,
} from "lucide-react";
import { type ComponentType, type KeyboardEvent, useCallback, useState } from "react";
import type { CameraFormat } from "../bindings/CameraFormat";
import type { FontStyle } from "../bindings/FontStyle";
import type { SourceKind } from "../bindings/SourceKind";
import type { SourceTypeId } from "../bindings/SourceTypeId";
import * as commands from "../bindings/commands";
import {
  ColorInput,
  Field,
  NumberInput,
  Segments,
  Select,
  TextArea,
  TextInput,
  Toggle,
} from "../components/fields";
import { pageAddress } from "../lib/address";
import { fps, size } from "../lib/format";
import type { SettingsOf } from "../lib/sources";
import { useApp } from "../state/app";
import { useLoaded } from "../state/loaded";
import { AudioDevicePicker, DevicePicker, PathPicker, WindowPicker } from "./pickers";

interface FormProps<T extends SourceTypeId> {
  settings: SettingsOf<T>;
  change: (settings: SettingsOf<T>) => void;
  /** The source exists already, so every change has an effect at once. */
  live: boolean;
}

function DisplayForm({ settings, change }: FormProps<"display">) {
  const list = useLoaded(commands.displays);
  return (
    <>
      <DevicePicker
        label="Display"
        list={list}
        value={settings.display_id}
        savedName={settings.display_name}
        none="Primary display"
        toOption={(d) => ({
          value: d.id,
          label: `${d.name} (${d.width} × ${d.height}${d.primary ? ", primary" : ""})`,
        })}
        onChange={(d) => change({ ...settings, display_id: d?.id ?? "", display_name: d?.name ?? "" })}
      />
      <Toggle
        label="Show the mouse pointer"
        checked={settings.capture_cursor}
        onChange={(capture_cursor) => change({ ...settings, capture_cursor })}
      />
      <Field
        label="Method"
        hint={
          settings.method === "desktop_duplication"
            ? "Does not work when Windows assigns the display to another graphics card."
            : undefined
        }
      >
        <Select
          value={settings.method}
          options={[
            { value: "auto", label: "Automatic" },
            { value: "graphics_capture", label: "Windows Graphics Capture" },
            { value: "desktop_duplication", label: "Desktop Duplication" },
          ]}
          onChange={(method) => change({ ...settings, method })}
        />
      </Field>
    </>
  );
}

function WindowForm({ settings, change }: FormProps<"window">) {
  return (
    <>
      <WindowPicker value={settings.target} onChange={(target) => change({ ...settings, target })} />
      <Field label="Find it again" hint="Used after the window or Rift Studio was closed.">
        <Select
          value={settings.matching}
          options={[
            { value: "program", label: "By program" },
            { value: "title", label: "By program and exact title" },
            { value: "window_type", label: "By program and window type" },
          ]}
          onChange={(matching) => change({ ...settings, matching })}
        />
      </Field>
      <Toggle
        label="Show the mouse pointer"
        checked={settings.capture_cursor}
        onChange={(capture_cursor) => change({ ...settings, capture_cursor })}
      />
      <Toggle
        label="Leave out title bar and borders"
        checked={settings.client_area_only}
        onChange={(client_area_only) => change({ ...settings, client_area_only })}
      />
    </>
  );
}

function GameForm({ settings, change }: FormProps<"game">) {
  return (
    <>
      <Field
        label="Capture"
        hint="Set the game to borderless window mode if nothing appears. Rift Studio does not modify games."
      >
        <Select
          value={settings.mode}
          options={[
            { value: "any_fullscreen", label: "Any program that fills the screen" },
            { value: "specific_window", label: "A certain window" },
          ]}
          onChange={(mode) => change({ ...settings, mode })}
        />
      </Field>
      {settings.mode === "specific_window" && (
        <WindowPicker value={settings.target} onChange={(target) => change({ ...settings, target })} />
      )}
      <Toggle
        label="Show the mouse pointer"
        checked={settings.capture_cursor}
        onChange={(capture_cursor) => change({ ...settings, capture_cursor })}
      />
    </>
  );
}

const formatKey = (f: CameraFormat) => `${f.size.width}x${f.size.height}@${f.fps.num}/${f.fps.den}`;

function CameraForm({ settings, change }: FormProps<"camera">) {
  const list = useLoaded(commands.cameras);
  const { device_id: camera } = settings;
  const loadFormats = useCallback(
    () => (camera ? commands.cameraFormats(camera) : Promise.resolve([])),
    [camera],
  );
  const formats = useLoaded(loadFormats);
  const known = formats.value ?? [];
  const current = settings.format;
  const options = [...(current && !known.some((f) => formatKey(f) === formatKey(current)) ? [current] : []), ...known];
  return (
    <>
      <DevicePicker
        label="Camera"
        list={list}
        value={camera}
        savedName={settings.device_name}
        none={list.value?.length === 0 ? "No camera found" : "Choose a camera"}
        toOption={(c) => ({ value: c.id, label: c.name })}
        onChange={(c) =>
          change({ device_id: c?.id ?? "", device_name: c?.name ?? "", format: null })
        }
      />
      {camera && (
        <Field label="Format" error={formats.error}>
          <Select
            value={current ? formatKey(current) : ""}
            options={[
              { value: "", label: "Automatic" },
              ...options.map((f) => ({
                value: formatKey(f),
                label: `${size(f.size)}, ${fps(f.fps)} fps`,
              })),
            ]}
            onChange={(key) =>
              change({ ...settings, format: options.find((f) => formatKey(f) === key) ?? null })
            }
          />
        </Field>
      )}
    </>
  );
}

function ImageForm({ settings, change }: FormProps<"image">) {
  return (
    <PathPicker
      label="File"
      choice="image"
      value={settings.path}
      empty="No picture chosen"
      onChange={(path) => change({ path })}
    />
  );
}

function MediaForm({ settings, change }: FormProps<"media">) {
  return (
    <>
      <PathPicker
        label="File"
        choice="media"
        value={settings.path}
        empty="No file chosen"
        onChange={(path) => change({ ...settings, path })}
      />
      <Toggle
        label="Repeat"
        checked={settings.looping}
        onChange={(looping) => change({ ...settings, looping })}
      />
      <Toggle
        label="Start over when the scene is shown"
        checked={settings.restart_when_shown}
        onChange={(restart_when_shown) => change({ ...settings, restart_when_shown })}
      />
    </>
  );
}

const STYLES: { key: keyof FontStyle; label: string; icon: typeof Bold }[] = [
  { key: "bold", label: "Bold", icon: Bold },
  { key: "italic", label: "Italic", icon: Italic },
  { key: "underline", label: "Underline", icon: Underline },
  { key: "strikethrough", label: "Strikethrough", icon: Strikethrough },
];

function TextForm({ settings, change }: FormProps<"text">) {
  const fonts = useLoaded(commands.fonts);
  const names = fonts.value ?? [];
  const canvas = useApp((a) => a.profile.profile.video.base);
  return (
    <>
      <Field label="Text" stacked>
        <TextArea
          rows={3}
          maxLength={20_000}
          value={settings.text}
          onChange={(text) => change({ ...settings, text })}
        />
      </Field>
      <Field label="Font" error={fonts.error}>
        <Select
          value={settings.font}
          options={[
            ...(names.includes(settings.font)
              ? []
              : [{ value: settings.font, label: fonts.loading ? settings.font : `${settings.font} (not installed)` }]),
            ...names.map((name) => ({ value: name, label: name })),
          ]}
          onChange={(font) => change({ ...settings, font })}
        />
      </Field>
      <Field label="Size">
        <NumberInput
          value={settings.size}
          onChange={(value) => change({ ...settings, size: value })}
          min={4}
          max={2000}
          unit="px"
        />
      </Field>
      <Field label="Style">
        <span className="segments">
          {STYLES.map(({ key, label, icon: Icon }) => (
            <label key={key} data-tip={label}>
              <input
                type="checkbox"
                aria-label={label}
                checked={settings.style[key]}
                onChange={(e) =>
                  change({ ...settings, style: { ...settings.style, [key]: e.target.checked } })
                }
              />
              <span>
                <Icon size={14} aria-hidden />
              </span>
            </label>
          ))}
        </span>
      </Field>
      <Field label="Color">
        <ColorInput
          label="Color of the text"
          withAlpha
          value={settings.color}
          onChange={(color) => change({ ...settings, color })}
        />
      </Field>
      <Toggle
        label="Background"
        checked={settings.background !== null}
        onChange={(on) => change({ ...settings, background: on ? "#000000a0" : null })}
      />
      {settings.background !== null && (
        <Field label="Color">
          <ColorInput
            label="Color of the background"
            withAlpha
            value={settings.background}
            onChange={(background) => change({ ...settings, background })}
          />
        </Field>
      )}
      <Field label="Outline">
        <NumberInput
          value={settings.outline_width}
          onChange={(outline_width) => change({ ...settings, outline_width })}
          min={0}
          max={100}
          digits={1}
          unit="px"
        />
      </Field>
      {settings.outline_width > 0 && (
        <Field label="Color">
          <ColorInput
            label="Color of the outline"
            withAlpha
            value={settings.outline_color}
            onChange={(outline_color) => change({ ...settings, outline_color })}
          />
        </Field>
      )}
      <Field label="Alignment">
        <Segments
          label="Alignment"
          value={settings.align}
          options={[
            { value: "left", label: "Left", content: <TextAlignStart size={14} aria-hidden /> },
            { value: "center", label: "Center", content: <TextAlignCenter size={14} aria-hidden /> },
            { value: "right", label: "Right", content: <TextAlignEnd size={14} aria-hidden /> },
          ]}
          onChange={(align) => change({ ...settings, align })}
        />
      </Field>
      <Toggle
        label="Fixed area with line breaks"
        checked={settings.area !== null}
        onChange={(on) =>
          change({
            ...settings,
            area: on
              ? { width: Math.round(canvas.width / 2), height: Math.round(canvas.height / 4) }
              : null,
          })
        }
      />
      {settings.area && (
        <>
          <SizeField
            label="Area"
            value={settings.area}
            onChange={(area) => change({ ...settings, area })}
          />
          <Field label="Position">
            <Segments
              label="Vertical position"
              value={settings.vertical_align}
              options={[
                { value: "top", label: "Top", content: <AlignStartVertical size={14} aria-hidden /> },
                { value: "middle", label: "Middle", content: <AlignCenterVertical size={14} aria-hidden /> },
                { value: "bottom", label: "Bottom", content: <AlignEndVertical size={14} aria-hidden /> },
              ]}
              onChange={(vertical_align) => change({ ...settings, vertical_align })}
            />
          </Field>
        </>
      )}
    </>
  );
}

function SizeField({
  label,
  value,
  onChange,
}: {
  label: string;
  value: { width: number; height: number };
  onChange: (value: { width: number; height: number }) => void;
}) {
  return (
    <Field label={label}>
      <span className="pair">
        <NumberInput
          label="Width"
          value={value.width}
          onChange={(width) => onChange({ ...value, width })}
          min={1}
          max={16_384}
        />
        <span aria-hidden>×</span>
        <NumberInput
          label="Height"
          value={value.height}
          onChange={(height) => onChange({ ...value, height })}
          min={1}
          max={16_384}
        />
      </span>
    </Field>
  );
}

function ColorForm({ settings, change }: FormProps<"color">) {
  return (
    <>
      <Field label="Color">
        <ColorInput
          label="Color"
          withAlpha
          value={settings.color}
          onChange={(color) => change({ ...settings, color })}
        />
      </Field>
      <SizeField
        label="Size"
        value={settings.size}
        onChange={(value) => change({ ...settings, size: value })}
      />
    </>
  );
}

function InputForm({ settings, change }: FormProps<"audio_input">) {
  return (
    <AudioDevicePicker
      flow="input"
      value={settings.device_id}
      savedName={settings.device_name}
      onChange={(device_id, device_name) => change({ device_id, device_name })}
    />
  );
}

function OutputForm({ settings, change }: FormProps<"audio_output">) {
  return (
    <AudioDevicePicker
      flow="output"
      value={settings.device_id}
      savedName={settings.device_name}
      hint="Records everything that this device plays."
      onChange={(device_id, device_name) => change({ device_id, device_name })}
    />
  );
}

/**
 * For texts that only make sense as a whole. While a source is shown, they count after Enter
 * or when the field is left, so that no half address is opened.
 */
function useWhole(live: boolean, saved: string, send: (text: string) => void) {
  const [draft, setDraft] = useState<string | null>(null);
  if (!live) return { value: saved, onChange: send };
  const commit = () => {
    if (draft !== null && draft !== saved) send(draft);
    setDraft(null);
  };
  return {
    value: draft ?? saved,
    onChange: setDraft,
    onBlur: commit,
    onKeyDown: (event: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      if (event.key === "Enter" && (event.ctrlKey || event.currentTarget.tagName === "INPUT")) commit();
    },
  };
}

function BrowserForm({ settings, change, live }: FormProps<"browser">) {
  // The program explains what is wrong with an address that is not one.
  const address = useWhole(live, settings.url, (text) =>
    change({ ...settings, url: live ? (pageAddress(text) ?? text.trim()) : text }),
  );
  const css = useWhole(live, settings.css, (text) => change({ ...settings, css: text }));
  return (
    <>
      <Field label="Address">
        <TextInput {...address} inputMode="url" placeholder="https://" maxLength={8000} />
      </Field>
      <SizeField
        label="Page size"
        value={settings.size}
        onChange={(value) => change({ ...settings, size: value })}
      />
      <Field label="Styles (CSS)" hint="Applied to the page, for example to hide its background." stacked>
        <TextArea {...css} rows={3} maxLength={100_000} spellCheck={false} />
      </Field>
      <Toggle
        label="Load again when shown"
        checked={settings.reload_when_shown}
        onChange={(reload_when_shown) => change({ ...settings, reload_when_shown })}
        hint={
          settings.reload_when_shown
            ? "The page is closed while it is hidden."
            : "The page stays open while it is hidden."
        }
      />
      <p className="form-note">Pages have no sound here and cannot be clicked.</p>
    </>
  );
}

const FORMS: { [T in SourceTypeId]: ComponentType<FormProps<T>> } = {
  display: DisplayForm,
  window: WindowForm,
  game: GameForm,
  camera: CameraForm,
  image: ImageForm,
  media: MediaForm,
  text: TextForm,
  color: ColorForm,
  browser: BrowserForm,
  audio_input: InputForm,
  audio_output: OutputForm,
};

export function SourceForm({
  kind,
  onChange,
  live = false,
}: {
  kind: SourceKind;
  onChange: (kind: SourceKind) => void;
  live?: boolean;
}) {
  // The form belongs to the same type as the settings, which TypeScript cannot follow.
  const Form = FORMS[kind.type] as ComponentType<{
    settings: SourceKind["settings"];
    change: (settings: SourceKind["settings"]) => void;
    live: boolean;
  }>;
  return (
    <Form
      settings={kind.settings}
      change={(settings) => onChange({ type: kind.type, settings } as SourceKind)}
      live={live}
    />
  );
}
