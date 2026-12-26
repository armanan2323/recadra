/**
 * Placement of sources on the canvas. The compositor does the same arithmetic in
 * `crates/recadra-scenes/src/transform.rs`, and shared test vectors keep both in agreement.
 */
import type { Align } from "../bindings/Align";
import type { Bounds } from "../bindings/Bounds";
import type { BoundsMode } from "../bindings/BoundsMode";
import type { Crop } from "../bindings/Crop";
import type { Rect } from "../bindings/Rect";
import type { Size } from "../bindings/Size";
import type { Transform } from "../bindings/Transform";
import type { Vec2 } from "../bindings/Vec2";

const FACTORS: Record<Align, Vec2> = {
  top_left: { x: 0, y: 0 },
  top: { x: 0.5, y: 0 },
  top_right: { x: 1, y: 0 },
  left: { x: 0, y: 0.5 },
  center: { x: 0.5, y: 0.5 },
  right: { x: 1, y: 0.5 },
  bottom_left: { x: 0, y: 1 },
  bottom: { x: 0.5, y: 1 },
  bottom_right: { x: 1, y: 1 },
};

export const ALIGNMENTS = Object.keys(FACTORS) as Align[];

/** An anchor as a fraction of width and height. */
export const factors = (align: Align): Vec2 => FACTORS[align];

export const add = (a: Vec2, b: Vec2): Vec2 => ({ x: a.x + b.x, y: a.y + b.y });
export const sub = (a: Vec2, b: Vec2): Vec2 => ({ x: a.x - b.x, y: a.y - b.y });

/** Turns a vector clockwise. */
export function rotate(v: Vec2, degrees: number): Vec2 {
  const [sin, cos] = [Math.sin((degrees * Math.PI) / 180), Math.cos((degrees * Math.PI) / 180)];
  return { x: v.x * cos - v.y * sin, y: v.x * sin + v.y * cos };
}

/** Limits the crop so that at least one pixel remains. */
export function clampCrop(crop: Crop, native: Size): Crop {
  const left = Math.min(crop.left, Math.max(0, native.width - 1));
  const top = Math.min(crop.top, Math.max(0, native.height - 1));
  return {
    left,
    top,
    right: Math.min(crop.right, Math.max(0, native.width - left - 1)),
    bottom: Math.min(crop.bottom, Math.max(0, native.height - top - 1)),
  };
}

/** Size of the source after cropping. */
export function visibleSize(crop: Crop, native: Size): Vec2 {
  const c = clampCrop(crop, native);
  return {
    x: Math.max(1, native.width - c.left - c.right),
    y: Math.max(1, native.height - c.top - c.bottom),
  };
}

function scaleInto(mode: BoundsMode, rx: number, ry: number): Vec2 {
  const same = (s: number) => ({ x: s, y: s });
  switch (mode) {
    case "stretch":
      return { x: rx, y: ry };
    case "fit":
      return same(Math.min(rx, ry));
    case "fill":
      return same(Math.max(rx, ry));
    case "fit_width":
      return same(rx);
    case "fit_height":
      return same(ry);
    case "max_only":
      return same(Math.min(rx, ry, 1));
  }
}

/** A transform resolved for a source of a known size. */
export interface Placement {
  /** Box that alignment, rotation and handles refer to, before rotation. */
  outer: Vec2;
  /** Size of the picture inside the box. */
  inner: Vec2;
  /** Position of the picture inside the box. */
  offset: Vec2;
  /** Visible part of the source in pixels. */
  source: { left: number; top: number; right: number; bottom: number };
}

export function place(t: Transform, native: Size): Placement {
  const crop = clampCrop(t.crop, native);
  const visible = visibleSize(t.crop, native);
  const source = {
    left: crop.left,
    top: crop.top,
    right: crop.left + visible.x,
    bottom: crop.top + visible.y,
  };
  if (!t.bounds) {
    const outer = { x: visible.x * t.scale.x, y: visible.y * t.scale.y };
    return { outer, inner: outer, offset: { x: 0, y: 0 }, source };
  }
  const { mode, size: outer, align } = t.bounds;
  const scale = scaleInto(mode, outer.x / visible.x, outer.y / visible.y);
  const f = factors(align);
  let inner = { x: visible.x * scale.x, y: visible.y * scale.y };
  if (mode === "fill") {
    const cut = {
      x: Math.max(0, inner.x - outer.x) / scale.x,
      y: Math.max(0, inner.y - outer.y) / scale.y,
    };
    source.left += cut.x * f.x;
    source.right -= cut.x * (1 - f.x);
    source.top += cut.y * f.y;
    source.bottom -= cut.y * (1 - f.y);
    inner = outer;
  }
  const offset = { x: (outer.x - inner.x) * f.x, y: (outer.y - inner.y) * f.y };
  return { outer, inner, offset, source };
}

/** Canvas position of a point of the box, given as a fraction of its size. */
export function pointOnBox(t: Transform, outer: Vec2, fraction: Vec2): Vec2 {
  const anchor = factors(t.align);
  const local = { x: (fraction.x - anchor.x) * outer.x, y: (fraction.y - anchor.y) * outer.y };
  return add(rotate(local, t.rotation), t.position);
}

const CORNERS: Vec2[] = [
  { x: 0, y: 0 },
  { x: 1, y: 0 },
  { x: 1, y: 1 },
  { x: 0, y: 1 },
];

/** Corners of the box on the canvas, clockwise from the top left. */
export const boxCorners = (t: Transform, native: Size): Vec2[] => {
  const { outer } = place(t, native);
  return CORNERS.map((c) => pointOnBox(t, outer, c));
};

/** Corners of the picture on the canvas, clockwise from the top left. */
export function pictureCorners(t: Transform, native: Size): Vec2[] {
  const { outer, inner, offset } = place(t, native);
  return CORNERS.map((c) =>
    pointOnBox(t, outer, {
      x: (offset.x + c.x * inner.x) / outer.x,
      y: (offset.y + c.y * inner.y) / outer.y,
    }),
  );
}

/** Whether a point of the canvas lies on the source. */
export function hits(t: Transform, native: Size, point: Vec2): boolean {
  const { outer } = place(t, native);
  const anchor = factors(t.align);
  const local = rotate(sub(point, t.position), -t.rotation);
  const x = local.x + anchor.x * outer.x;
  const y = local.y + anchor.y * outer.y;
  return x >= 0 && y >= 0 && x <= outer.x && y <= outer.y;
}

/** The upright rectangle around some points. */
export function around(points: Vec2[]): Rect {
  const xs = points.map((p) => p.x);
  const ys = points.map((p) => p.y);
  const [x, y] = [Math.min(...xs), Math.min(...ys)];
  return { x, y, width: Math.max(...xs) - x, height: Math.max(...ys) - y };
}

/** Removes the tiny errors of calculations, so that 0 is stored as 0. */
function tidied(t: Transform): Transform {
  const round = (v: Vec2, parts: number): Vec2 => ({
    x: Math.round(v.x * parts) / parts,
    y: Math.round(v.y * parts) / parts,
  });
  return {
    ...t,
    position: round(t.position, 1000),
    scale: round(t.scale, 1_000_000_000),
    bounds: t.bounds && { ...t.bounds, size: round(t.bounds.size, 1000) },
  };
}

/** Gives the box a new size while the opposite side of `handle` stays in place. */
export function withBoxSize(t: Transform, native: Size, handle: Vec2, target: Vec2): Transform {
  const { outer } = place(t, native);
  const fixed = { x: 1 - handle.x, y: 1 - handle.y };
  const anchorPoint = pointOnBox(t, outer, fixed);
  const next = { x: Math.max(1, target.x), y: Math.max(1, target.y) };
  const anchor = factors(t.align);
  const local = { x: (anchor.x - fixed.x) * next.x, y: (anchor.y - fixed.y) * next.y };
  const position = add(anchorPoint, rotate(local, t.rotation));
  if (t.bounds) return tidied({ ...t, position, bounds: { ...t.bounds, size: next } });
  const visible = visibleSize(t.crop, native);
  return tidied({ ...t, position, scale: { x: next.x / visible.x, y: next.y / visible.y } });
}

/** Size of the box when one of its handles is pulled to a point of the canvas. */
export function pullHandle(
  t: Transform,
  native: Size,
  handle: Vec2,
  to: Vec2,
  keepRatio: boolean,
): Vec2 {
  const { outer } = place(t, native);
  const fixed = pointOnBox(t, outer, { x: 1 - handle.x, y: 1 - handle.y });
  const pulled = rotate(sub(to, fixed), -t.rotation);
  const width = handle.x === 0.5 ? outer.x : handle.x === 1 ? pulled.x : -pulled.x;
  const height = handle.y === 0.5 ? outer.y : handle.y === 1 ? pulled.y : -pulled.y;
  const corner = handle.x !== 0.5 && handle.y !== 0.5;
  if (!corner || !keepRatio) return { x: Math.max(1, width), y: Math.max(1, height) };
  // The point on the diagonal that is closest to the pointer.
  const factor = (width * outer.x + height * outer.y) / (outer.x ** 2 + outer.y ** 2);
  const smallest = Math.max(1 / outer.x, 1 / outer.y);
  const scale = Math.max(smallest, factor);
  return { x: outer.x * scale, y: outer.y * scale };
}

/** The same picture without a bounding box, so that its edges can be cropped. */
export function withoutBounds(t: Transform, native: Size): Transform {
  if (!t.bounds) return t;
  const { outer, inner, offset, source } = place(t, native);
  const anchor = factors(t.align);
  const position = pointOnBox(t, outer, {
    x: (offset.x + anchor.x * inner.x) / outer.x,
    y: (offset.y + anchor.y * inner.y) / outer.y,
  });
  const crop = {
    left: Math.round(source.left),
    top: Math.round(source.top),
    right: Math.max(0, Math.round(native.width - source.right)),
    bottom: Math.max(0, Math.round(native.height - source.bottom)),
  };
  const visible = visibleSize(crop, native);
  const scale = { x: inner.x / visible.x, y: inner.y / visible.y };
  return { ...t, position, crop, scale, bounds: null };
}

/** Moves the edges next to a handle inwards or outwards and leaves the rest in place. */
export function cropTo(start: Transform, native: Size, handle: Vec2, to: Vec2): Transform {
  const t = withoutBounds(start, native);
  const { outer } = place(t, native);
  const target = pullHandle(t, native, handle, to, false);
  const visible = visibleSize(t.crop, native);
  // A flipped source shows its right edge on the left.
  const [near, far] = t.flip_horizontal ? (["right", "left"] as const) : (["left", "right"] as const);
  const [upper, lower] = t.flip_vertical ? (["bottom", "top"] as const) : (["top", "bottom"] as const);
  const crop = { ...t.crop };
  if (handle.x !== 0.5) {
    const edge = handle.x === 0 ? near : far;
    const removed = Math.round((outer.x - target.x) / t.scale.x);
    crop[edge] = Math.min(Math.max(0, crop[edge] + removed), crop[edge] + visible.x - 1);
  }
  if (handle.y !== 0.5) {
    const edge = handle.y === 0 ? upper : lower;
    const removed = Math.round((outer.y - target.y) / t.scale.y);
    crop[edge] = Math.min(Math.max(0, crop[edge] + removed), crop[edge] + visible.y - 1);
  }
  // Keep the opposite edge where it is.
  const next = visibleSize(crop, native);
  const size = { x: next.x * t.scale.x, y: next.y * t.scale.y };
  const { position } = withBoxSize(t, native, handle, size);
  return tidied({ ...t, crop, position });
}

const canvasBounds = (canvas: Size, mode: BoundsMode): Bounds => ({
  mode,
  size: { x: canvas.width, y: canvas.height },
  align: "center",
});

/** Lets a source cover the canvas in one of three ways. */
export const coverCanvas = (t: Transform, canvas: Size, mode: BoundsMode): Transform => ({
  ...t,
  position: { x: 0, y: 0 },
  align: "top_left",
  scale: { x: 1, y: 1 },
  rotation: 0,
  bounds: canvasBounds(canvas, mode),
});

/** Moves a source so that the middle of its outline is the middle of the canvas. */
export function centerOnCanvas(t: Transform, native: Size, canvas: Size): Transform {
  const box = around(boxCorners(t, native));
  return tidied({
    ...t,
    position: {
      x: t.position.x + canvas.width / 2 - box.x - box.width / 2,
      y: t.position.y + canvas.height / 2 - box.y - box.height / 2,
    },
  });
}

/** Turns a source around the middle of its box. */
export function turnTo(t: Transform, native: Size, degrees: number): Transform {
  const { outer } = place(t, native);
  const middle = pointOnBox(t, outer, { x: 0.5, y: 0.5 });
  const anchor = factors(t.align);
  const local = { x: (anchor.x - 0.5) * outer.x, y: (anchor.y - 0.5) * outer.y };
  const rotation = normalizeAngle(degrees);
  return tidied({ ...t, rotation, position: add(middle, rotate(local, rotation)) });
}

/** Changes which point of the box the position refers to, without moving the source. */
export function withAnchor(t: Transform, native: Size, align: Align): Transform {
  const { outer } = place(t, native);
  return tidied({ ...t, align, position: pointOnBox(t, outer, factors(align)) });
}

/** An angle from -180 (excluded) to 180. */
export function normalizeAngle(degrees: number): number {
  const turned = ((degrees % 360) + 360) % 360;
  return turned > 180 ? turned - 360 : turned;
}

/** Position of the canvas inside the preview, as the compositor draws it. */
export function pictureArea(canvas: Size, area: Size): Rect {
  if (canvas.width * canvas.height === 0 || area.width * area.height === 0) {
    return { x: 0, y: 0, width: 0, height: 0 };
  }
  const byWidth = canvas.width * area.height >= canvas.height * area.width;
  const width = byWidth ? area.width : (canvas.width * area.height) / canvas.height;
  const height = byWidth ? (canvas.height * area.width) / canvas.width : area.height;
  return {
    x: Math.round((area.width - width) / 2),
    y: Math.round((area.height - height) / 2),
    width: Math.max(1, Math.round(width)),
    height: Math.max(1, Math.round(height)),
  };
}

/** Lines that an edge can snap to. */
export interface SnapLines {
  x: number[];
  y: number[];
}

/** Edges and middle of the canvas, and edges of the other sources. */
export function snapLines(canvas: Size, others: Rect[]): SnapLines {
  const lines: SnapLines = {
    x: [0, canvas.width / 2, canvas.width],
    y: [0, canvas.height / 2, canvas.height],
  };
  for (const box of others) {
    lines.x.push(box.x, box.x + box.width);
    lines.y.push(box.y, box.y + box.height);
  }
  return lines;
}

export interface Snap {
  step: number;
  line: number | null;
}

/** Finds the smallest step that brings one of the positions onto a line. */
export function snapStep(positions: number[], lines: number[], distance: number): Snap {
  let best = { step: 0, line: null as number | null };
  let smallest = distance;
  for (const position of positions) {
    for (const line of lines) {
      const step = line - position;
      if (Math.abs(step) <= smallest) {
        smallest = Math.abs(step);
        best = { step, line };
      }
    }
  }
  return best;
}

/**
 * Moves a source on the canvas. Its edges and its middle stick to lines nearby. Everywhere
 * else its edges go to whole pixels, where pictures are sharp.
 */
export function moveBy(
  t: Transform,
  native: Size,
  by: Vec2,
  snap: { lines: SnapLines; distance: number } | null,
): { transform: Transform; x: number | null; y: number | null } {
  const moved = { ...t, position: add(t.position, by) };
  const box = around(boxCorners(moved, native));
  const settle = (axis: "x" | "y", length: number): Snap => {
    // Without a movement in this direction, the position must stay exactly as it is.
    if (by[axis] === 0) return { step: 0, line: null };
    const start = box[axis];
    if (snap) {
      const edges = [start, start + length / 2, start + length];
      const found = snapStep(edges, snap.lines[axis], snap.distance);
      if (found.line !== null) return found;
    }
    return { step: Math.round(start) - start, line: null };
  };
  const x = settle("x", box.width);
  const y = settle("y", box.height);
  const position = add(moved.position, { x: x.step, y: y.step });
  return { transform: tidied({ ...moved, position }), x: x.line, y: y.line };
}
