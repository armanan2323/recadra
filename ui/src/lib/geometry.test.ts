import { describe, expect, it } from "vitest";
import vectors from "../../../tests/fixtures/transforms.json";
import type { Size } from "../bindings/Size";
import type { Transform } from "../bindings/Transform";
import type { Vec2 } from "../bindings/Vec2";
import { TRANSFORM_DEFAULTS } from "../bindings/defaults";
import {
  ALIGNMENTS,
  around,
  boxCorners,
  centerOnCanvas,
  cropTo,
  factors,
  hits,
  moveBy,
  normalizeAngle,
  pictureArea,
  pictureCorners,
  place,
  pointOnBox,
  pullHandle,
  snapLines,
  snapStep,
  turnTo,
  withAnchor,
  withBoxSize,
  withoutBounds,
} from "./geometry";

interface Vector {
  native: Size;
  transform: Transform;
  corners: [number, number][];
}
const cases = vectors as Vector[];

/** The compositor uses 32-bit numbers, which are less exact far away from the canvas. */
const near = (a: Vec2, b: Vec2) =>
  Math.hypot(a.x - b.x, a.y - b.y) <= Math.max(0.02, Math.hypot(b.x, b.y) * 2e-7);

const expectClose = (actual: Vec2[], expected: Vec2[]) => {
  expect(actual).toHaveLength(expected.length);
  actual.forEach((p, n) => {
    const other = expected[n];
    if (!other || !near(p, other)) expect(p).toEqual(other);
  });
};

/** Sources that are large enough to be pulled with the pointer. */
const visible = cases.filter(({ transform, native }) => {
  const { outer } = place(transform, native);
  return outer.x > 8 && outer.y > 8;
});

describe("placement", () => {
  it("agrees with the compositor for all shared vectors", () => {
    expect(cases.length).toBeGreaterThan(100);
    expect(visible.length).toBeGreaterThan(100);
    for (const { transform, native, corners } of cases) {
      expectClose(
        pictureCorners(transform, native),
        corners.map(([x, y]) => ({ x, y })),
      );
    }
  });

  it("finds points on and beside a source", () => {
    for (const { transform, native } of cases) {
      const { outer } = place(transform, native);
      expect(hits(transform, native, pointOnBox(transform, outer, { x: 0.5, y: 0.5 }))).toBe(true);
      expect(hits(transform, native, pointOnBox(transform, outer, { x: 1.2, y: 0.5 }))).toBe(false);
      expect(hits(transform, native, pointOnBox(transform, outer, { x: 0.5, y: -0.2 }))).toBe(false);
    }
  });
});

describe("editing", () => {
  const handles = [0, 0.5, 1].flatMap((x) => [0, 0.5, 1].map((y) => ({ x, y })));

  it("keeps the opposite side in place while resizing", () => {
    for (const { transform, native } of cases) {
      for (const handle of handles) {
        const fixed = { x: 1 - handle.x, y: 1 - handle.y };
        const before = pointOnBox(transform, place(transform, native).outer, fixed);
        const next = withBoxSize(transform, native, handle, { x: 321, y: 123 });
        const { outer } = place(next, native);
        expectClose([outer], [{ x: 321, y: 123 }]);
        expectClose([pointOnBox(next, outer, fixed)], [before]);
      }
    }
  });

  it("follows the pointer with a pulled corner", () => {
    for (const { transform, native } of visible) {
      const handle = { x: 1, y: 1 };
      const { outer } = place(transform, native);
      const to = pointOnBox(transform, outer, { x: 1.5, y: 1.25 });
      expectClose([pullHandle(transform, native, handle, to, false)], [{ x: outer.x * 1.5, y: outer.y * 1.25 }]);
      const kept = pullHandle(transform, native, handle, to, true);
      expect(kept.x / kept.y).toBeCloseTo(outer.x / outer.y, 6);
    }
  });

  it("never makes a source smaller than one pixel", () => {
    const { transform, native } = cases[0] ?? expect.fail("no vectors");
    const outside = pointOnBox(transform, place(transform, native).outer, { x: -3, y: -3 });
    for (const keepRatio of [true, false]) {
      const size = pullHandle(transform, native, { x: 1, y: 1 }, outside, keepRatio);
      expect(Math.min(size.x, size.y)).toBeGreaterThanOrEqual(0.999);
    }
  });

  it("turns a source around its middle", () => {
    for (const { transform, native } of cases) {
      const middle = (t: Transform) => pointOnBox(t, place(t, native).outer, { x: 0.5, y: 0.5 });
      const turned = turnTo(transform, native, transform.rotation + 77);
      expectClose([middle(turned)], [middle(transform)]);
      expect(turned.rotation).toBeCloseTo(normalizeAngle(transform.rotation + 77), 6);
    }
  });

  it("changes the anchor without moving anything", () => {
    for (const { transform, native } of cases) {
      for (const align of ALIGNMENTS) {
        expectClose(boxCorners(withAnchor(transform, native, align), native), boxCorners(transform, native));
      }
    }
  });

  it("shows the same picture without a bounding box", () => {
    for (const { transform, native } of cases) {
      const free = withoutBounds(transform, native);
      expect(free.bounds).toBeNull();
      expectClose(pictureCorners(free, native), pictureCorners(transform, native));
    }
  });

  it("crops at the pulled edge only", () => {
    for (const { transform, native } of visible) {
      const start = withoutBounds(transform, native);
      const { outer } = place(start, native);
      if (outer.x < 8) continue;
      const to = pointOnBox(start, outer, { x: 0.5, y: 0.5 });
      const cropped = cropTo(start, native, { x: 1, y: 0.5 }, to);
      const [topLeft, , , bottomLeft] = boxCorners(start, native);
      const [newTopLeft, , , newBottomLeft] = boxCorners(cropped, native);
      expectClose([newTopLeft, newBottomLeft] as Vec2[], [topLeft, bottomLeft] as Vec2[]);
      // Whole pixels of the source are removed, so the edge can miss the pointer by half of one.
      const { outer: rest } = place(cropped, native);
      expect(Math.abs(rest.x - outer.x / 2)).toBeLessThanOrEqual(Math.abs(start.scale.x) + 0.01);
      expect(rest.y).toBeCloseTo(outer.y, 6);
    }
  });

  it("centers the outline on the canvas", () => {
    const canvas = { width: 1920, height: 1080 };
    for (const { transform, native } of cases) {
      const box = around(boxCorners(centerOnCanvas(transform, native, canvas), native));
      expectClose([{ x: box.x + box.width / 2, y: box.y + box.height / 2 }], [{ x: 960, y: 540 }]);
    }
  });
});

describe("preview", () => {
  it("fits the canvas into the preview and centers it", () => {
    const canvas = { width: 1920, height: 1080 };
    expect(pictureArea(canvas, { width: 960, height: 700 })).toEqual({ x: 0, y: 80, width: 960, height: 540 });
    expect(pictureArea(canvas, { width: 2000, height: 540 })).toEqual({ x: 520, y: 0, width: 960, height: 540 });
    expect(pictureArea(canvas, { width: 0, height: 540 }).width).toBe(0);
  });

  it("snaps to the closest line within reach", () => {
    expect(snapStep([98, 300], [0, 100, 305], 10)).toEqual({ step: 2, line: 100 });
    expect(snapStep([50], [0, 100], 10)).toEqual({ step: 0, line: null });
    expect(snapStep([100], [100], 0)).toEqual({ step: 0, line: 100 });
  });

  it("moves sources to whole pixels or onto lines", () => {
    const native = { width: 101, height: 50 };
    const canvas = { width: 1920, height: 1080 };
    const start: Transform = { ...TRANSFORM_DEFAULTS, align: "center", position: { x: 300, y: 200 } };
    const lines = snapLines(canvas, []);
    // An odd width around a whole position has its edges between pixels.
    const free = moveBy(start, native, { x: 10.3, y: 7.7 }, null);
    expect(around(boxCorners(free.transform, native))).toEqual({ x: 260, y: 183, width: 101, height: 50 });
    expect([free.x, free.y]).toEqual([null, null]);
    // The right edge and the upper edge are near the edges of the canvas.
    const snapped = moveBy(start, native, { x: 1565.2, y: -171.1 }, { lines, distance: 10 });
    expect(around(boxCorners(snapped.transform, native))).toEqual({ x: 1819, y: 0, width: 101, height: 50 });
    expect([snapped.x, snapped.y]).toEqual([1920, 0]);
  });

  it("does not touch the direction in which nothing moves", () => {
    const native = { width: 100, height: 50 };
    const start: Transform = { ...TRANSFORM_DEFAULTS, position: { x: 300, y: 4.25 } };
    const lines = snapLines({ width: 1920, height: 1080 }, []);
    const { transform, y } = moveBy(start, native, { x: 40, y: 0 }, { lines, distance: 10 });
    expect(transform.position).toEqual({ x: 340, y: 4.25 });
    expect(y).toBeNull();
  });

  it("knows every anchor", () => {
    expect(ALIGNMENTS).toHaveLength(9);
    expect(factors("bottom_right")).toEqual({ x: 1, y: 1 });
  });
});
