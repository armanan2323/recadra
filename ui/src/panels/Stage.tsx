import { type PointerEvent, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Rect } from "../bindings/Rect";
import type { SceneItem } from "../bindings/SceneItem";
import type { Source } from "../bindings/Source";
import type { Transform } from "../bindings/Transform";
import type { Vec2 } from "../bindings/Vec2";
import * as commands from "../bindings/commands";
import { Button } from "../components/Button";
import { openContextMenu } from "../components/Menu";
import {
  add,
  around,
  boxCorners,
  cropTo,
  hits,
  moveBy,
  pictureArea,
  place,
  pointOnBox,
  pullHandle,
  rotate,
  snapLines,
  snapStep,
  sub,
  turnTo,
  withBoxSize,
} from "../lib/geometry";
import { cx } from "../lib/cx";
import { itemMenu, nativeSize } from "../lib/menus";
import { hasVideo } from "../lib/sources";
import { said, t } from "../lib/text";
import { updateSettings } from "../state/actions";
import { app, useApp } from "../state/app";
import { useLive } from "../state/live";
import { useStatus } from "../state/status";
import { inspect, openDialog, select, useView } from "../state/view";

/** Room around the picture for the handles of sources that reach its edge. */
const MARGIN = 14;
const HANDLE = 9;
/** Distance of the handle for turning from the edge. */
const TURN_DISTANCE = 24;

const HANDLES: Vec2[] = [
  { x: 0, y: 0 },
  { x: 0.5, y: 0 },
  { x: 1, y: 0 },
  { x: 1, y: 0.5 },
  { x: 1, y: 1 },
  { x: 0.5, y: 1 },
  { x: 0, y: 1 },
  { x: 0, y: 0.5 },
];

const CURSORS = ["ew-resize", "nwse-resize", "ns-resize", "nesw-resize"];

/** The arrow that points in the direction in which a handle moves. */
function handleCursor(handle: Vec2, rotation: number): string {
  const angle = (Math.atan2(handle.y - 0.5, handle.x - 0.5) * 180) / Math.PI + rotation;
  return CURSORS[(((Math.round(angle / 45) % 4) + 4) % 4) as 0 | 1 | 2 | 3] ?? "default";
}

interface Placed {
  item: SceneItem;
  source: Source;
}

/** Sources of the current scene that have a picture, from front to back. */
function visibleItems(): Placed[] {
  const { collection } = app().scenes;
  const scene = collection.scenes.find((s) => s.id === collection.current_scene);
  return (scene?.items ?? []).flatMap((item) => {
    const source = collection.sources.find((s) => s.id === item.source_id);
    return source && item.visible && hasVideo(source) ? [{ item, source }] : [];
  });
}

interface Drag {
  item: SceneItem;
  source: Source;
  native: { width: number; height: number };
  start: Transform;
  /** Canvas position where the movement began. */
  from: Vec2;
  /** What is being changed. `null` moves the whole source. */
  handle: Vec2 | "turn" | null;
  crop: boolean;
  moved: boolean;
}

interface Guides {
  x: number | null;
  y: number | null;
}
const NO_GUIDES: Guides = { x: null, y: null };

/** Position of the picture inside the stage, in CSS pixels, or nothing without room for it. */
function useStageArea(canvas: { width: number; height: number }) {
  const stage = useRef<HTMLDivElement>(null);
  const [picture, setPicture] = useState<Rect | null>(null);
  const { width, height } = canvas;
  useLayoutEffect(() => {
    const element = stage.current;
    if (!element) return;
    let last = "";
    const measure = () => {
      const box = element.getBoundingClientRect();
      const scale = window.devicePixelRatio;
      // The compositor works with the physical pixels of the window.
      const x = Math.round((box.left + MARGIN) * scale);
      const y = Math.round((box.top + MARGIN) * scale);
      const size = {
        width: Math.max(0, Math.round((box.right - MARGIN) * scale) - x),
        height: Math.max(0, Math.round((box.bottom - MARGIN) * scale) - y),
      };
      const key = [x, y, size.width, size.height, width, height].join();
      if (key === last) return;
      last = key;
      void commands.setPreviewBounds(x, y, size).catch(() => undefined);
      const area = pictureArea({ width, height }, size);
      setPicture(
        area.width === 0
          ? null
          : {
              x: (x + area.x) / scale - box.left,
              y: (y + area.y) / scale - box.top,
              width: area.width / scale,
              height: area.height / scale,
            },
      );
    };
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    window.addEventListener("resize", measure);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [width, height]);
  return { stage, picture };
}

export function Stage() {
  const canvas = useApp((a) => a.profile.profile.video.base);
  const previewOn = useApp((a) => a.settings.preview_enabled);
  useApp((a) => a.scenes);
  const problem = useStatus((s) => s?.engine.graphics.problem ?? null);
  // New sizes of sources change where their edges are.
  useStatus((s) =>
    s?.engine.graphics.sources.map((x) => `${x.size?.width}x${x.size?.height}`).join(),
  );
  const onAir = useStatus(
    (s) => s?.recorder.phase === "recording" || s?.streamer.phase === "live",
  );
  const selection = useView((v) => v.selection);
  const { stage, picture } = useStageArea(canvas);
  const drag = useRef<Drag | null>(null);
  const [hovered, setHovered] = useState<string | null>(null);
  const [guides, setGuides] = useState<Guides>(NO_GUIDES);
  const [cursor, setCursor] = useState("default");
  const [live, setLive] = useLive<{ item: SceneItem; transform: Transform } | null>(null, (value) =>
    value
      ? commands.edit({
          type: "set_transform",
          scene: app().scenes.collection.current_scene,
          item: value.item.id,
          transform: value.transform,
        })
      : Promise.resolve(),
  );

  const scale = picture ? picture.width / canvas.width : 1;
  const toStage = useCallback(
    (p: Vec2): Vec2 => ({ x: (picture?.x ?? 0) + p.x * scale, y: (picture?.y ?? 0) + p.y * scale }),
    [picture, scale],
  );
  const toCanvas = (event: { clientX: number; clientY: number }): Vec2 => {
    const box = stage.current?.getBoundingClientRect();
    return {
      x: (event.clientX - (box?.left ?? 0) - (picture?.x ?? 0)) / scale,
      y: (event.clientY - (box?.top ?? 0) - (picture?.y ?? 0)) / scale,
    };
  };

  const items = visibleItems();
  const chosen = items.find((p) => p.item.id === selection?.item);
  const transformOf = (item: SceneItem) =>
    live?.item.id === item.id ? live.transform : item.transform;

  /** The source at a position. The selected one wins, so that it can be moved. */
  const itemAt = (point: Vec2, below: boolean): Placed | undefined => {
    const hit = items.filter(({ item, source }) => {
      const native = nativeSize(source.id, item.transform);
      return !item.locked && native && hits(item.transform, native, point);
    });
    const current = hit.findIndex((p) => p.item.id === selection?.item);
    if (below) return hit[(current + 1) % hit.length];
    return hit[current] ?? hit[0];
  };

  const startDrag = (event: PointerEvent, placed: Placed, handle: Drag["handle"]) => {
    const native = nativeSize(placed.source.id, placed.item.transform);
    if (!native || placed.item.locked) return;
    stage.current?.setPointerCapture(event.pointerId);
    drag.current = {
      ...placed,
      native,
      start: placed.item.transform,
      from: toCanvas(event),
      handle,
      crop: event.altKey && handle !== null && handle !== "turn",
      moved: false,
    };
  };

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button === 1 || !picture || !previewOn) return;
    const target = event.target instanceof Element ? event.target : null;
    const name = target?.getAttribute("data-handle");
    stage.current?.focus({ preventScroll: true });
    if (event.button === 0 && name && chosen) {
      startDrag(event, chosen, name === "turn" ? "turn" : (HANDLES[Number(name)] ?? null));
      return;
    }
    const placed = itemAt(toCanvas(event), event.altKey);
    select(placed ? { source: placed.source.id, item: placed.item.id } : null);
    if (placed && event.button === 0) startDrag(event, placed, null);
  };

  /** Lines of the canvas and of other sources that edges stick to. */
  const linesFor = (d: Drag) => {
    const others = items
      .filter((p) => p.item.id !== d.item.id)
      .flatMap(({ item, source }) => {
        const native = nativeSize(source.id, item.transform);
        return native ? [around(boxCorners(item.transform, native))] : [];
      });
    return snapLines(canvas, others);
  };

  const dragTo = (d: Drag, event: PointerEvent): { transform: Transform; guides: Guides } => {
    const { settings } = app();
    const snaps = settings.snapping && !event.ctrlKey;
    let to = toCanvas(event);
    if (d.handle === "turn") {
      const { outer } = place(d.start, d.native);
      const middle = pointOnBox(d.start, outer, { x: 0.5, y: 0.5 });
      const v = sub(to, middle);
      let angle = (Math.atan2(v.y, v.x) * 180) / Math.PI + 90;
      const quarter = Math.round(angle / 45) * 45;
      if (event.shiftKey) angle = Math.round(angle / 15) * 15;
      else if (snaps && Math.abs(angle - quarter) < 3) angle = quarter;
      return { transform: turnTo(d.start, d.native, Math.round(angle * 10) / 10), guides: NO_GUIDES };
    }
    const lines = linesFor(d);
    if (d.handle === null) {
      const by = sub(to, d.from);
      // Only along the axis with the larger movement.
      if (event.shiftKey) by[Math.abs(by.x) > Math.abs(by.y) ? "y" : "x"] = 0;
      const snap = snaps ? { lines, distance: settings.snap_distance } : null;
      const { transform, x, y } = moveBy(d.start, d.native, by, snap);
      return { transform, guides: { x, y } };
    }
    let found = NO_GUIDES;
    if (snaps && d.start.rotation % 90 === 0) {
      const x = snapStep([to.x], lines.x, settings.snap_distance);
      const y = snapStep([to.y], lines.y, settings.snap_distance);
      to = add(to, { x: x.step, y: y.step });
      // An edge only moves in one direction.
      const direction = rotate({ x: d.handle.x - 0.5, y: d.handle.y - 0.5 }, d.start.rotation);
      found = {
        x: Math.abs(direction.x) > 0.01 ? x.line : null,
        y: Math.abs(direction.y) > 0.01 ? y.line : null,
      };
    }
    if (d.crop) return { transform: cropTo(d.start, d.native, d.handle, to), guides: found };
    const { outer } = place(d.start, d.native);
    const pulled = pullHandle(d.start, d.native, d.handle, to, !event.shiftKey);
    const size = {
      x: pulled.x === outer.x ? outer.x : Math.round(pulled.x),
      y: pulled.y === outer.y ? outer.y : Math.round(pulled.y),
    };
    return { transform: withBoxSize(d.start, d.native, d.handle, size), guides: found };
  };

  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (!picture) return;
    const d = drag.current;
    if (!d) {
      const target = event.target instanceof Element ? event.target : null;
      if (target?.hasAttribute("data-handle")) return;
      const placed = previewOn ? itemAt(toCanvas(event), event.altKey) : undefined;
      setHovered(placed?.item.id ?? null);
      setCursor(placed ? "move" : "default");
      return;
    }
    const by = sub(toCanvas(event), d.from);
    // A click with an unsteady hand must not move anything.
    if (!d.moved && Math.hypot(by.x, by.y) * scale < 3) return;
    d.moved = true;
    const next = dragTo(d, event);
    setGuides(next.guides);
    setLive({ item: d.item, transform: next.transform });
  };

  const endDrag = () => {
    drag.current = null;
    setGuides(NO_GUIDES);
  };

  // Escape puts a source back while it is being moved.
  useEffect(() => {
    const cancel = (event: KeyboardEvent) => {
      const d = drag.current;
      if (event.key !== "Escape" || !d) return;
      event.stopPropagation();
      drag.current = null;
      setGuides(NO_GUIDES);
      if (d.moved) setLive({ item: d.item, transform: d.start });
    };
    window.addEventListener("keydown", cancel, true);
    return () => window.removeEventListener("keydown", cancel, true);
  }, [setLive]);

  const onKeyDown = (event: React.KeyboardEvent) => {
    const steps: Partial<Record<string, Vec2>> = {
      ArrowLeft: { x: -1, y: 0 },
      ArrowRight: { x: 1, y: 0 },
      ArrowUp: { x: 0, y: -1 },
      ArrowDown: { x: 0, y: 1 },
    };
    const step = steps[event.key];
    if (step && chosen && !event.altKey) {
      event.preventDefault();
      if (chosen.item.locked) return;
      const by = event.shiftKey ? 10 : 1;
      const transform = transformOf(chosen.item);
      const position = add(transform.position, { x: step.x * by, y: step.y * by });
      setLive({ item: chosen.item, transform: { ...transform, position } });
    } else if (event.key === "Escape" && chosen) {
      select(null);
    } else if (event.key === "Enter" && chosen) {
      inspect({ source: chosen.source.id, item: chosen.item.id });
    }
  };

  const outline = (placed: Placed): Vec2[] | null => {
    const transform = transformOf(placed.item);
    const native = nativeSize(placed.source.id, transform);
    return native && boxCorners(transform, native).map(toStage);
  };
  const points = (corners: Vec2[]) => corners.map((p) => `${p.x},${p.y}`).join(" ");
  const hoveredItem = items.find((p) => p.item.id === hovered && p.item.id !== chosen?.item.id);
  const hoveredCorners = hoveredItem && outline(hoveredItem);
  const corners = chosen && outline(chosen);
  const rotation = chosen ? transformOf(chosen.item).rotation : 0;
  const middle = (a: Vec2 | undefined, b: Vec2 | undefined): Vec2 => ({
    x: ((a?.x ?? 0) + (b?.x ?? 0)) / 2,
    y: ((a?.y ?? 0) + (b?.y ?? 0)) / 2,
  });
  const top = corners ? middle(corners[0], corners[1]) : { x: 0, y: 0 };
  const turnHandle = add(top, rotate({ x: 0, y: -TURN_DISTANCE }, rotation));
  const handleAt = (h: Vec2): Vec2 => {
    const [a, b, c, d] = corners ?? [];
    const upper = { x: (a?.x ?? 0) * (1 - h.x) + (b?.x ?? 0) * h.x, y: (a?.y ?? 0) * (1 - h.x) + (b?.y ?? 0) * h.x };
    const lower = { x: (d?.x ?? 0) * (1 - h.x) + (c?.x ?? 0) * h.x, y: (d?.y ?? 0) * (1 - h.x) + (c?.y ?? 0) * h.x };
    return { x: upper.x * (1 - h.y) + lower.x * h.y, y: upper.y * (1 - h.y) + lower.y * h.y };
  };
  const covered = !!problem || !previewOn;

  return (
    <div
      ref={stage}
      className={cx("stage", covered && "stage-covered")}
      role="application"
      aria-label={
        chosen
          ? t("Preview. {name} is selected. The arrow keys move it.", { name: chosen.source.name })
          : t("Preview. Select a source to move it with the arrow keys.")
      }
      tabIndex={0}
      style={{ cursor }}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onPointerLeave={() => setHovered(null)}
      onKeyDown={onKeyDown}
      onDoubleClick={() => {
        if (chosen) inspect({ source: chosen.source.id, item: chosen.item.id });
      }}
      onContextMenu={(event) => {
        if (chosen) openContextMenu(event, chosen.source.name, itemMenu(chosen.item, chosen.source));
        else event.preventDefault();
      }}
    >
      {covered ? (
        <div className="stage-message">
          {problem ? (
            <p>{said(problem)}</p>
          ) : (
            <>
              <p>{t("The preview is off. Recording and streaming work as usual.")}</p>
              <Button onClick={() => void updateSettings({ preview_enabled: true })}>
                {t("Turn on preview")}
              </Button>
            </>
          )}
        </div>
      ) : (
        picture && (
          <svg className="stage-overlay" aria-hidden>
            <rect
              className={cx("stage-frame", onAir && "stage-frame-on-air")}
              x={picture.x - 1.5}
              y={picture.y - 1.5}
              width={picture.width + 3}
              height={picture.height + 3}
            />
            {hoveredCorners && <polygon className="outline-hover" points={points(hoveredCorners)} />}
            {guides.x !== null && (
              <line
                className="guide"
                x1={toStage({ x: guides.x, y: 0 }).x}
                x2={toStage({ x: guides.x, y: 0 }).x}
                y1={picture.y}
                y2={picture.y + picture.height}
              />
            )}
            {guides.y !== null && (
              <line
                className="guide"
                y1={toStage({ x: 0, y: guides.y }).y}
                y2={toStage({ x: 0, y: guides.y }).y}
                x1={picture.x}
                x2={picture.x + picture.width}
              />
            )}
            {corners && (
              <>
                <polygon
                  className={cx("outline", chosen.item.locked && "outline-locked")}
                  points={points(corners)}
                />
                {!chosen.item.locked && (
                  <>
                    <line
                      className="outline"
                      x1={top.x}
                      y1={top.y}
                      x2={turnHandle.x}
                      y2={turnHandle.y}
                    />
                    <circle
                      className="handle"
                      data-handle="turn"
                      cx={turnHandle.x}
                      cy={turnHandle.y}
                      r={5}
                      style={{ cursor: "grab" }}
                    />
                    {HANDLES.map((h, index) => {
                      const at = handleAt(h);
                      return (
                        <rect
                          key={index}
                          className="handle"
                          data-handle={index}
                          x={at.x - HANDLE / 2}
                          y={at.y - HANDLE / 2}
                          width={HANDLE}
                          height={HANDLE}
                          transform={`rotate(${rotation} ${at.x} ${at.y})`}
                          style={{ cursor: handleCursor(h, rotation) }}
                        />
                      );
                    })}
                  </>
                )}
              </>
            )}
          </svg>
        )
      )}
      {!covered && items.length === 0 && picture && (
        <div className="stage-hint" style={{ left: picture.x, top: picture.y, width: picture.width, height: picture.height }}>
          <p>{t("Nothing to show yet.")}</p>
          <Button onClick={() => openDialog({ type: "add_source" })}>{t("Add source")}</Button>
        </div>
      )}
    </div>
  );
}

