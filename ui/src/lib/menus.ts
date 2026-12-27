/** Entries of menus that are used in several places. */
import {
  ArrowDown,
  ArrowDownToLine,
  ArrowUp,
  ArrowUpToLine,
  Copy,
  Eye,
  EyeOff,
  Lock,
  LockOpen,
  Pencil,
  Settings2,
  SlidersHorizontal,
  Trash2,
} from "lucide-react";
import type { Scene } from "../bindings/Scene";
import type { SceneItem } from "../bindings/SceneItem";
import type { Source } from "../bindings/Source";
import type { Transform } from "../bindings/Transform";
import { TRANSFORM_DEFAULTS } from "../bindings/defaults";
import type { MenuEntry, MenuItem } from "../components/Menu";
import { duplicateItem, edit, removeGlobalAudio, removeItem, removeScene } from "../state/actions";
import { app } from "../state/app";
import { currentStatus } from "../state/status";
import { inspect, select, useView } from "../state/view";
import { centerOnCanvas, coverCanvas, normalizeAngle, turnTo } from "./geometry";
import { hasAudio, hasVideo } from "./sources";
import { t } from "./text";

/** Size of the picture of a source. Without a picture yet, the box of its place counts. */
export function nativeSize(source: string, transform: Transform) {
  const known = currentStatus()?.engine.graphics.sources.find((s) => s.source === source)?.size;
  if (known) return known;
  const { x, y } = transform.bounds?.size ?? { x: 0, y: 0 };
  return x > 0 && y > 0 ? { width: Math.round(x), height: Math.round(y) } : null;
}

export const setTransform = (item: SceneItem, transform: Transform) =>
  edit({
    type: "set_transform",
    scene: app().scenes.collection.current_scene,
    item: item.id,
    transform,
  });

export function transformMenu(item: SceneItem, source: Source): MenuItem[] {
  const canvas = app().profile.profile.video.base;
  const native = nativeSize(source.id, item.transform);
  const now = item.transform;
  const apply = (next: Transform) => () => void setTransform(item, next);
  const locked = item.locked;
  const turn = (by: number): MenuItem => ({
    label: by > 0 ? t("Rotate right") : t("Rotate left"),
    disabled: locked || !native,
    run: () => native && void setTransform(item, turnTo(now, native, normalizeAngle(now.rotation + by))),
  });
  return [
    { label: t("Fit to canvas"), disabled: locked, run: apply(coverCanvas(now, canvas, "fit")) },
    { label: t("Fill canvas"), disabled: locked, run: apply(coverCanvas(now, canvas, "fill")) },
    { label: t("Stretch to canvas"), disabled: locked, run: apply(coverCanvas(now, canvas, "stretch")) },
    {
      label: t("Center on canvas"),
      disabled: locked || !native,
      run: () => native && void setTransform(item, centerOnCanvas(now, native, canvas)),
    },
    turn(90),
    turn(-90),
    {
      label: t("Flip horizontally"),
      checked: now.flip_horizontal,
      disabled: locked,
      run: apply({ ...now, flip_horizontal: !now.flip_horizontal }),
    },
    {
      label: t("Flip vertically"),
      checked: now.flip_vertical,
      disabled: locked,
      run: apply({ ...now, flip_vertical: !now.flip_vertical }),
    },
    { label: t("Original size"), disabled: locked, run: apply(structuredClone(TRANSFORM_DEFAULTS)) },
  ];
}

export function itemMenu(item: SceneItem, source: Source): MenuEntry[] {
  const { collection } = app().scenes;
  const scene = collection.current_scene;
  const items = collection.scenes.find((s) => s.id === scene)?.items ?? [];
  const index = items.findIndex((i) => i.id === item.id);
  const move = (to: "up" | "down" | "top" | "bottom") => () =>
    void edit({ type: "move_item", scene, item: item.id, to });
  const target = { source: source.id, item: item.id };
  const first = index <= 0;
  const last = index === items.length - 1;
  return [
    { label: t("Properties"), icon: Settings2, run: () => inspect(target) },
    { label: t("Filters"), icon: SlidersHorizontal, run: () => inspect(target, "filters") },
    ...(hasVideo(source)
      ? [
          {
            label: t("Position and size"),
            items: [
              ...transformMenu(item, source),
              "line" as const,
              { label: t("Exact values"), run: () => inspect(target, "position") },
            ],
          },
        ]
      : []),
    {
      label: t("Order"),
      items: [
        { label: t("Move up"), icon: ArrowUp, keys: "Alt+Up", disabled: first, run: move("up") },
        { label: t("Move down"), icon: ArrowDown, keys: "Alt+Down", disabled: last, run: move("down") },
        { label: t("Move to front"), icon: ArrowUpToLine, disabled: first, run: move("top") },
        { label: t("Move to back"), icon: ArrowDownToLine, disabled: last, run: move("bottom") },
      ],
    },
    "line",
    {
      label: item.visible ? t("Hide") : t("Show"),
      icon: item.visible ? EyeOff : Eye,
      run: () => void edit({ type: "set_visible", scene, item: item.id, visible: !item.visible }),
    },
    {
      label: item.locked ? t("Unlock position") : t("Lock position"),
      icon: item.locked ? LockOpen : Lock,
      run: () => void edit({ type: "set_locked", scene, item: item.id, locked: !item.locked }),
    },
    "line",
    {
      label: t("Rename"),
      icon: Pencil,
      keys: "F2",
      run: () => {
        select(target);
        useView.setState({ renaming: item.id });
      },
    },
    {
      label: t("Duplicate"),
      icon: Copy,
      keys: "Ctrl+D",
      run: () => void duplicateItem(item, "copy"),
    },
    { label: t("Show a second time"), run: () => void duplicateItem(item, "reference") },
    {
      label: t("Remove"),
      icon: Trash2,
      keys: "Delete",
      danger: true,
      run: () => void removeItem(item, source),
    },
  ];
}

export function globalAudioMenu(source: Source): MenuEntry[] {
  const target = { source: source.id, item: null };
  return [
    { label: t("Properties"), icon: Settings2, run: () => inspect(target) },
    { label: t("Filters"), icon: SlidersHorizontal, run: () => inspect(target, "filters") },
    { label: t("Sound settings"), run: () => inspect(target, "sound") },
    "line",
    {
      label: t("Remove from all scenes"),
      icon: Trash2,
      danger: true,
      run: () => void removeGlobalAudio(source),
    },
  ];
}

export function sceneMenu(scene: Scene): MenuEntry[] {
  const { scenes } = app().scenes.collection;
  const index = scenes.findIndex((s) => s.id === scene.id);
  const move = (to: "up" | "down") => () => void edit({ type: "move_scene", scene: scene.id, to });
  const duplicate = (mode: "reference" | "copy") => () =>
    void edit({ type: "duplicate_scene", scene: scene.id, mode });
  return [
    { label: t("Rename"), icon: Pencil, keys: "F2", run: () => useView.setState({ renaming: scene.id }) },
    {
      label: t("Duplicate"),
      icon: Copy,
      items: [
        { label: t("With the same sources"), run: duplicate("reference") },
        { label: t("With copies of its sources"), run: duplicate("copy") },
      ],
    },
    "line",
    { label: t("Move up"), icon: ArrowUp, keys: "Alt+Up", disabled: index <= 0, run: move("up") },
    {
      label: t("Move down"),
      icon: ArrowDown,
      keys: "Alt+Down",
      disabled: index === scenes.length - 1,
      run: move("down"),
    },
    "line",
    {
      label: t("Delete"),
      icon: Trash2,
      keys: "Delete",
      danger: true,
      disabled: scenes.length === 1,
      run: () => void removeScene(scene),
    },
  ];
}

/** Sources that are heard at the moment: those of all scenes, then those of this one. */
export function heardSources(): Source[] {
  const { collection } = app().scenes;
  const scene = collection.scenes.find((s) => s.id === collection.current_scene);
  const ids = new Set([
    ...collection.global_audio,
    ...(scene?.items.map((i) => i.source_id) ?? []),
  ]);
  return [...ids]
    .map((id) => collection.sources.find((s) => s.id === id))
    .filter((s): s is Source => s !== undefined && hasAudio(s));
}
