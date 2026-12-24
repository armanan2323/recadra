import { act, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Edit } from "../bindings/Edit";
import type { Transform } from "../bindings/Transform";
import { load } from "../state/app";
import { setStatus } from "../state/status";
import { select } from "../state/view";
import { backend } from "../test/backend";
import { sampleSnapshot, sampleStatus } from "../test/sample";
import { Stage } from "./Stage";

/** Shows the stage at a position and with a size in the window. */
function show(width: number, height: number) {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue(
    new DOMRect(100, 50, width, height),
  );
  const { container } = render(<Stage />);
  act(() => void window.dispatchEvent(new Event("resize")));
  const stage = container.querySelector(".stage");
  if (!stage) throw new Error("There is no stage.");
  return { stage, handles: () => [...container.querySelectorAll("[data-handle]")] };
}

const drag = (on: Element, from: [number, number], to: [number, number], keys: object = {}) => {
  const at = ([clientX, clientY]: [number, number]) => ({ clientX, clientY, pointerId: 1, ...keys });
  fireEvent.pointerDown(on, { button: 0, ...at(from) });
  fireEvent.pointerMove(on, at(to));
  fireEvent.pointerUp(on, at(to));
};

const lastTransform = (): Transform => {
  const edit = backend.sent("edit").at(-1)?.["edit"] as Edit | undefined;
  if (edit?.type !== "set_transform") throw new Error("Nothing was moved.");
  return edit.transform;
};

describe("the stage", () => {
  beforeEach(() => {
    load(sampleSnapshot());
    setStatus(sampleStatus());
    select({ source: "text", item: "i1" });
  });
  afterEach(() => {
    vi.restoreAllMocks();
    select(null);
  });

  it("moves the source under the pointer", () => {
    // Half of the size of the canvas, with a margin of 14 pixels.
    const { stage } = show(988, 568);
    drag(stage, [164, 84], [224, 114]);
    expect(lastTransform().position).toEqual({ x: 120, y: 60 });
  });

  it("resizes a source at a handle", () => {
    const { handles } = show(988, 568);
    const corner = handles().find((h) => h.getAttribute("data-handle") === "4");
    if (!corner) throw new Error("There is no handle.");
    drag(corner, [314, 114], [414, 139], { ctrlKey: true });
    expect(lastTransform().scale).toEqual({ x: 1.5, y: 1.5 });
  });

  it("offers nothing to grab while there is no room for the picture", () => {
    for (const [width, height] of [
      [988, 20],
      [20, 568],
      [0, 0],
    ] as const) {
      const { stage, handles } = show(width, height);
      expect(handles()).toHaveLength(0);
      drag(stage, [114, 64], [164, 84]);
      fireEvent.pointerMove(stage, { clientX: 120, clientY: 70 });
    }
    expect(backend.sent("edit")).toHaveLength(0);
  });
});
