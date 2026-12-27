import { FlipHorizontal2, FlipVertical2, Link2, Link2Off } from "lucide-react";
import { useState } from "react";
import type { Align } from "../bindings/Align";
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
import { type Plain, t } from "../lib/text";
import { app, useApp } from "../state/app";
import { useLive } from "../state/live";
import { useSourceState } from "../state/status";

const FAR = 100_000;

const MODES: Record<BoundsMode | "none", Plain> = {
  none: "None, use its own size",
  fit: "Fit inside",
  fill: "Fill and cut off",
  stretch: "Stretch",
  fit_width: "Match the width",
  fit_height: "Match the height",
  max_only: "Only make smaller",
};

const FILTERS: Record<ScaleFilter, Plain> = {
  point: "Hard pixels",
  bilinear: "Bilinear (fast)",
  bicubic: "Bicubic (sharp)",
  lanczos: "Lanczos (sharpest)",
  area: "Area (for strong reduction)",
};

const EDGES: { key: keyof Crop; label: Plain; name: Plain }[] = [
  { key: "left", label: "Left", name: "Crop left" },
  { key: "top", label: "Top", name: "Crop top" },
  { key: "right", label: "Right", name: "Crop right" },
  { key: "bottom", label: "Bottom", name: "Crop bottom" },
];

const ANCHORS: Record<Align, Plain> = {
  top_left: "top left",
  top: "top",
  top_right: "top right",
  left: "left",
  center: "center",
  right: "right",
  bottom_left: "bottom left",
  bottom: "bottom",
  bottom_right: "bottom right",
};

export function PositionForm({ item, source }: { item: SceneItem; source: Source }) {
  const canvas = useApp((a) => a.profile.profile.video.base);
  // Reads the size again when the source starts to deliver pictures.
  useSourceState(source.id);
  const [linked, setLinked] = useState(true);
  const [now, change] = useLive<Transform>(item.transform, (transform) =>
    commands.edit({
      type: "set_transform",
      scene: app().scenes.collection.current_scene,
      item: item.id,
      transform,
    }),
  );
  const native = nativeSize(source.id, now);
  const outer = native && place(now, native).outer;
  const setSize = (next: { x: number; y: number }) => {
    if (!native) return;
    if (now.bounds) {
      change({ ...now, bounds: { ...now.bounds, size: next } });
    } else {
      const visible = visibleSize(now.crop, native);
      change({ ...now, scale: { x: next.x / visible.x, y: next.y / visible.y } });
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
          <p>{t("The position is locked.")}</p>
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
            {t("Unlock")}
          </Button>
        </div>
      )}
      <fieldset disabled={item.locked} className="plain-fieldset">
        <div className="button-row">
          <Button onClick={() => change(coverCanvas(now, canvas, "fit"))}>{t("Fit")}</Button>
          <Button onClick={() => change(coverCanvas(now, canvas, "fill"))}>{t("Fill")}</Button>
          <Button onClick={() => change(coverCanvas(now, canvas, "stretch"))}>{t("Stretch")}</Button>
          <Button disabled={!native} onClick={() => native && change(centerOnCanvas(now, native, canvas))}>
            {t("Center")}
          </Button>
          <Button onClick={() => change(structuredClone(TRANSFORM_DEFAULTS))}>{t("Reset")}</Button>
        </div>
        <Field label={t("Position")}>
          <span className="pair">
            <NumberInput
              label={t("Horizontal position")}
              value={now.position.x}
              onChange={(x) => change({ ...now, position: { ...now.position, x } })}
              min={-FAR}
              max={FAR}
              digits={1}
            />
            <NumberInput
              label={t("Vertical position")}
              value={now.position.y}
              onChange={(y) => change({ ...now, position: { ...now.position, y } })}
              min={-FAR}
              max={FAR}
              digits={1}
              unit="px"
            />
          </span>
        </Field>
        <Field label={t("Size")} hint={native ? undefined : t("Known when the source shows a picture.")}>
          <span className="pair">
            <NumberInput
              label={t("Width")}
              value={outer?.x ?? 0}
              onChange={(value) => setSide("x", value)}
              min={1}
              max={FAR}
              digits={1}
              disabled={!native}
            />
            <IconButton
              icon={linked ? Link2 : Link2Off}
              label={linked ? t("Width and height change together") : t("Width and height are independent")}
              size={14}
              aria-pressed={linked}
              onClick={() => setLinked(!linked)}
            />
            <NumberInput
              label={t("Height")}
              value={outer?.y ?? 0}
              onChange={(value) => setSide("y", value)}
              min={1}
              max={FAR}
              digits={1}
              disabled={!native}
            />
          </span>
        </Field>
        <Field label={t("Rotation")}>
          <span className="pair">
            <NumberInput
              label={t("Rotation")}
              value={now.rotation}
              onChange={(rotation) => change({ ...now, rotation })}
              min={-360}
              max={360}
              digits={1}
              unit="°"
            />
            <IconButton
              icon={FlipHorizontal2}
              label={t("Flip horizontally")}
              aria-pressed={now.flip_horizontal}
              className={cx(now.flip_horizontal && "is-on")}
              onClick={() => change({ ...now, flip_horizontal: !now.flip_horizontal })}
            />
            <IconButton
              icon={FlipVertical2}
              label={t("Flip vertically")}
              aria-pressed={now.flip_vertical}
              className={cx(now.flip_vertical && "is-on")}
              onClick={() => change({ ...now, flip_vertical: !now.flip_vertical })}
            />
          </span>
        </Field>
        <Field label={t("Anchor")} hint={t("The point that the position refers to.")}>
          <span className="anchor" role="radiogroup" aria-label={t("Anchor")}>
            {ALIGNMENTS.map((align) => (
              <button
                key={align}
                type="button"
                role="radio"
                aria-checked={now.align === align}
                aria-label={t(ANCHORS[align])}
                onClick={() => change(native ? withAnchor(now, native, align) : { ...now, align })}
              />
            ))}
          </span>
        </Field>
        <Field
          label={t("Crop")}
          hint={t("Pixels to remove from each edge. In the preview, hold Alt and pull a handle.")}
        >
          <span className="crop">
            {EDGES.map(({ key, label, name }) => (
              <span key={key}>
                <span aria-hidden>{t(label)}</span>
                <NumberInput
                  label={t(name)}
                  value={now.crop[key]}
                  onChange={(value) => change({ ...now, crop: { ...now.crop, [key]: value } })}
                  min={0}
                  max={16_384}
                />
              </span>
            ))}
          </span>
        </Field>
        <Field label={t("Box")} hint={t("Keeps its place on the canvas when the source changes its size.")}>
          <Select
            value={now.bounds?.mode ?? "none"}
            options={(Object.keys(MODES) as (BoundsMode | "none")[]).map((value) => ({
              value,
              label: t(MODES[value]),
            }))}
            onChange={(mode) => {
              if (mode === "none") change(native ? withoutBounds(now, native) : { ...now, bounds: null });
              else {
                const box = now.bounds?.size ?? outer ?? { x: canvas.width, y: canvas.height };
                change({
                  ...now,
                  scale: { x: 1, y: 1 },
                  bounds: { mode, size: box, align: now.bounds?.align ?? "center" },
                });
              }
            }}
          />
        </Field>
        <Field label={t("Scaling")}>
          <Select
            value={now.filter}
            options={(Object.keys(FILTERS) as ScaleFilter[]).map((value) => ({
              value,
              label: t(FILTERS[value]),
            }))}
            onChange={(filter) => change({ ...now, filter })}
          />
        </Field>
      </fieldset>
    </>
  );
}
