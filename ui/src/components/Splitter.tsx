import { type KeyboardEvent, type PointerEvent, useRef } from "react";

export interface SplitterProps {
  label: string;
  /** Direction in which the border can be moved. */
  axis: "x" | "y";
  value: number;
  min: number;
  max: number;
  /** The panel lies to the right of or below the border. */
  reversed?: boolean;
  onChange: (value: number) => void;
  onDone: () => void;
  onReset: () => void;
}

/** The border between two panels, which the pointer or the arrow keys can move. */
export function Splitter({
  label,
  axis,
  value,
  min,
  max,
  reversed = false,
  onChange,
  onDone,
  onReset,
}: SplitterProps) {
  const drag = useRef<{ from: number; value: number } | null>(null);
  const direction = reversed ? -1 : 1;
  const limit = (v: number) => Math.round(Math.min(Math.max(max, min), Math.max(min, v)));
  const at = (event: PointerEvent) => (axis === "x" ? event.clientX : event.clientY);
  const onKeyDown = (event: KeyboardEvent) => {
    const [less, more] = axis === "x" ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
    const step = event.key === less ? -16 : event.key === more ? 16 : 0;
    if (step !== 0) {
      event.preventDefault();
      onChange(limit(value + step * direction));
      onDone();
    } else if (event.key === "Enter") {
      onReset();
      onDone();
    }
  };
  return (
    <div
      role="separator"
      tabIndex={0}
      aria-label={label}
      aria-orientation={axis === "x" ? "vertical" : "horizontal"}
      aria-valuenow={Math.round(value)}
      aria-valuemin={Math.round(min)}
      aria-valuemax={Math.round(max)}
      className={`splitter splitter-${axis}`}
      onKeyDown={onKeyDown}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { from: at(event), value };
      }}
      onPointerMove={(event) => {
        if (!drag.current) return;
        onChange(limit(drag.current.value + (at(event) - drag.current.from) * direction));
      }}
      onLostPointerCapture={() => {
        if (drag.current) onDone();
        drag.current = null;
      }}
      onDoubleClick={() => {
        onReset();
        onDone();
      }}
    />
  );
}
