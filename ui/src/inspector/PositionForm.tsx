import { FlipHorizontal2, FlipVertical2, Link2, Link2Off } from "lucide-react";
import { useState } from "react";
import type { BoundsMode } from "../bindings/BoundsMode";
import type { Crop } from "../bindings/Crop";
import type { ScaleFilter } from "../bindings/ScaleFilter";
import type { SceneItem } from "../bindings/SceneItem";
import type { Source } from "../bindings/Source";
import type { Transform } from "../bindings/Transform";
import * as commands from "../bindings/commands";
import { TRANSFORM_DEFAULTS } from "../bindings/defaults";
import { Button, IconButton } from "../components/Button";
import { Field, NumberInput, Select } from "../components/fields";
import { cx } from "../lib/cx";
import {
  ALIGNMENTS,
  centerOnCanvas,
  coverCanvas,
  place,
  visibleSize,
  withAnchor,
  withoutBounds,
} from "../lib/geometry";
import { nativeSize } from "../lib/menus";
import { app, useApp } from "../state/app";
import { useLive } from "../state/live";
import { useSourceState } from "../state/status";

const FAR = 100_000;

const MODES: Record<BoundsMode | "none", string> = {
  none: "None, use its own size",
  fit: "Fit inside",
  fill: "Fill and cut off",
  stretch: "Stretch",
  fit_width: "Match the width",
  fit_height: "Match the height",
  max_only: "Only make smaller",
};

const FILTERS: Record<ScaleFilter, string> = {
  point: "Hard pixels",
  bilinear: "Bilinear (fast)",
  bicubic: "Bicubic (sharp)",
  lanczos: "Lanczos (sharpest)",
  area: "Area (for strong reduction)",
};

const EDGES: { key: keyof Crop; label: string }[] = [
  { key: "left", label: "Left" },
  { key: "top", label: "Top" },
  { key: "right", label: "Right" },
  { key: "bottom", label: "Bottom" },
];

export function PositionForm({ item, source }: { item: SceneItem; source: Source }) {
  const canvas = useApp((a) => a.profile.profile.video.base);
  // Reads the size again when the source starts to deliver pictures.
  useSourceState(source.id);
  const [linked, setLinked] = useState(true);
  const [t, change] = useLive<Transform>(item.transform, (transform) =>
    commands.edit({
      type: "set_transform",
      scene: app().scenes.collection.current_scene,
      item: item.id,
      transform,
    }),
  );
  const native = nativeSize(source.id, t);
  const outer = native && place(t, native).outer;
  const setSize = (next: { x: number; y: number }) => {
    if (!native) return;
    if (t.bounds) {
      change({ ...t, bounds: { ...t.bounds, size: next } });
    } else {
      const visible = visibleSize(t.crop, native);
      change({ ...t, scale: { x: next.x / visible.x, y: next.y / visible.y } });
    }
  };
  const setSide = (axis: "x" | "y", value: number) => {
    if (!outer) return;
    const factor = value / outer[axis];
    setSize(
      linked ? { x: outer.x * factor, y: outer.y * factor } : { ...outer, [axis]: value },
    );
  };
  return (
    <>
      {item.locked && (
        <div className="problem">
          <p>The position is locked.</p>
          <Button
            onClick={() =>
              void commands.edit({
                type: "set_locked",
                scene: app().scenes.collection.current_scene,
                item: item.id,
                locked: false,
              })
            }
          >
            Unlock
          </Button>
        </div>
      )}
      <fieldset disabled={item.locked} className="plain-fieldset">
        <div className="button-row">
          <Button onClick={() => change(coverCanvas(t, canvas, "fit"))}>Fit</Button>
          <Button onClick={() => change(coverCanvas(t, canvas, "fill"))}>Fill</Button>
          <Button onClick={() => change(coverCanvas(t, canvas, "stretch"))}>Stretch</Button>
          <Button disabled={!native} onClick={() => native && change(centerOnCanvas(t, native, canvas))}>
            Center
          </Button>
          <Button onClick={() => change(structuredClone(TRANSFORM_DEFAULTS))}>Reset</Button>
        </div>
        <Field label="Position">
          <span className="pair">
            <NumberInput
              label="Horizontal position"
              value={t.position.x}
              onChange={(x) => change({ ...t, position: { ...t.position, x } })}
              min={-FAR}
              max={FAR}
              digits={1}
            />
            <NumberInput
              label="Vertical position"
              value={t.position.y}
              onChange={(y) => change({ ...t, position: { ...t.position, y } })}
              min={-FAR}
              max={FAR}
              digits={1}
              unit="px"
            />
          </span>
        </Field>
        <Field label="Size" hint={native ? undefined : "Known when the source shows a picture."}>
          <span className="pair">
            <NumberInput
              label="Width"
              value={outer?.x ?? 0}
              onChange={(value) => setSide("x", value)}
              min={1}
              max={FAR}
              digits={1}
              disabled={!native}
            />
            <IconButton
              icon={linked ? Link2 : Link2Off}
              label={linked ? "Width and height change together" : "Width and height are independent"}
              size={14}
              aria-pressed={linked}
              onClick={() => setLinked(!linked)}
            />
            <NumberInput
              label="Height"
              value={outer?.y ?? 0}
              onChange={(value) => setSide("y", value)}
              min={1}
              max={FAR}
              digits={1}
              disabled={!native}
            />
          </span>
        </Field>
        <Field label="Rotation">
          <span className="pair">
            <NumberInput
              label="Rotation"
              value={t.rotation}
              onChange={(rotation) => change({ ...t, rotation })}
              min={-360}
              max={360}
              digits={1}
              unit="°"
            />
            <IconButton
              icon={FlipHorizontal2}
              label="Flip horizontally"
              aria-pressed={t.flip_horizontal}
              className={cx(t.flip_horizontal && "is-on")}
              onClick={() => change({ ...t, flip_horizontal: !t.flip_horizontal })}
            />
            <IconButton
              icon={FlipVertical2}
              label="Flip vertically"
              aria-pressed={t.flip_vertical}
              className={cx(t.flip_vertical && "is-on")}
              onClick={() => change({ ...t, flip_vertical: !t.flip_vertical })}
            />
          </span>
        </Field>
        <Field label="Anchor" hint="The point that the position refers to.">
          <span className="anchor" role="radiogroup" aria-label="Anchor">
            {ALIGNMENTS.map((align) => (
              <button
                key={align}
                type="button"
                role="radio"
                aria-checked={t.align === align}
                aria-label={align.replace("_", " ")}
                onClick={() => change(native ? withAnchor(t, native, align) : { ...t, align })}
              />
            ))}
          </span>
        </Field>
        <Field
          label="Crop"
          hint="Pixels to remove from each edge. In the preview, hold Alt and pull a handle."
        >
          <span className="crop">
            {EDGES.map(({ key, label }) => (
              <span key={key}>
                <span aria-hidden>{label}</span>
                <NumberInput
                  label={`Crop ${label.toLowerCase()}`}
                  value={t.crop[key]}
                  onChange={(value) => change({ ...t, crop: { ...t.crop, [key]: value } })}
                  min={0}
                  max={16_384}
                />
              </span>
            ))}
          </span>
        </Field>
        <Field label="Box" hint="Keeps its place on the canvas when the source changes its size.">
          <Select
            value={t.bounds?.mode ?? "none"}
            options={(Object.keys(MODES) as (BoundsMode | "none")[]).map((value) => ({
              value,
              label: MODES[value],
            }))}
            onChange={(mode) => {
              if (mode === "none") change(native ? withoutBounds(t, native) : { ...t, bounds: null });
              else {
                const box = t.bounds?.size ?? outer ?? { x: canvas.width, y: canvas.height };
                change({
                  ...t,
                  scale: { x: 1, y: 1 },
                  bounds: { mode, size: box, align: t.bounds?.align ?? "center" },
                });
              }
            }}
          />
        </Field>
        <Field label="Scaling">
          <Select
            value={t.filter}
            options={(Object.keys(FILTERS) as ScaleFilter[]).map((value) => ({
              value,
              label: FILTERS[value],
            }))}
            onChange={(filter) => change({ ...t, filter })}
          />
        </Field>
      </fieldset>
    </>
  );
}
