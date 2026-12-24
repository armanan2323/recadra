import { type KeyboardEvent, type PointerEvent, type ReactNode, useRef, useState } from "react";
import { cx } from "../lib/cx";

export interface RowInfo {
  selected: boolean;
  /** Belongs to the control that stands for the whole row. */
  main: { tabIndex: number; "data-main": true };
}

export interface SortableListProps<T extends { id: string }> {
  label: string;
  items: T[];
  selected: string | null;
  /** Called with the position that the entry should have afterwards. */
  onMove: (item: T, index: number) => void;
  onKey?: (event: KeyboardEvent, item: T) => void;
  onMenu?: (event: React.MouseEvent, item: T) => void;
  children: (item: T, row: RowInfo) => ReactNode;
}

const DRAG_START = 5;

interface Drag {
  id: string;
  /** Position between the entries, from 0 to the number of entries. */
  gap: number;
}

/**
 * A list whose entries can be moved with the pointer or with Alt and the arrow keys.
 * The arrow keys also reach every control of a row.
 */
export function SortableList<T extends { id: string }>({
  label,
  items,
  selected,
  onMove,
  onKey,
  onMenu,
  children,
}: SortableListProps<T>) {
  const list = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const pointer = useRef<{ id: string; y: number; moved: boolean } | null>(null);
  const tabStop = items.some((i) => i.id === selected) ? selected : items[0]?.id;

  const rows = () => [...(list.current?.querySelectorAll<HTMLElement>(":scope > [data-row]") ?? [])];
  const gapAt = (y: number) => {
    const middles = rows().map((r) => {
      const box = r.getBoundingClientRect();
      return box.top + box.height / 2;
    });
    const index = middles.findIndex((middle) => y < middle);
    return index < 0 ? middles.length : index;
  };
  const finish = (cancelled: boolean) => {
    const from = drag ? items.findIndex((i) => i.id === drag.id) : -1;
    const item = items[from];
    if (drag && item && !cancelled) {
      // Taking the entry out moves those behind it forward.
      const to = drag.gap > from ? drag.gap - 1 : drag.gap;
      if (to !== from) onMove(item, to);
    }
    setDrag(null);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    const target = event.target instanceof HTMLElement ? event.target : null;
    const row = target?.closest<HTMLElement>("[data-row]");
    if (!row || target instanceof HTMLInputElement) return;
    const index = items.findIndex((i) => i.id === row.dataset["row"]);
    const item = items[index];
    if (!item) return;
    const down = event.key === "ArrowDown";
    if (down || event.key === "ArrowUp") {
      event.preventDefault();
      const next = index + (down ? 1 : -1);
      if (event.altKey) {
        if (next >= 0 && next < items.length) onMove(item, next);
        return;
      }
      const controls = [...row.querySelectorAll<HTMLElement>("button")];
      const column = controls.findIndex((c) => c === target);
      const others = [...(rows()[next]?.querySelectorAll<HTMLElement>("button") ?? [])];
      (others[column] ?? others[0])?.focus();
    } else if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
      event.preventDefault();
      const controls = [...row.querySelectorAll<HTMLElement>("button")];
      const column = controls.findIndex((c) => c === target);
      controls[column + (event.key === "ArrowRight" ? 1 : -1)]?.focus();
    } else {
      onKey?.(event, item);
    }
  };

  const onPointerDown = (event: PointerEvent, item: T) => {
    const target = event.target instanceof HTMLElement ? event.target : null;
    if (event.button !== 0 || !target?.closest("[data-main]")) return;
    pointer.current = { id: item.id, y: event.clientY, moved: false };
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const start = pointer.current;
    if (!start) return;
    if (!start.moved && Math.abs(event.clientY - start.y) > DRAG_START) {
      start.moved = true;
      event.currentTarget.setPointerCapture(event.pointerId);
    }
    if (start.moved) setDrag({ id: start.id, gap: gapAt(event.clientY) });
  };

  return (
    <div
      ref={list}
      role="grid"
      aria-label={label}
      className="list"
      onKeyDown={onKeyDown}
      onPointerMove={onPointerMove}
      onPointerUp={() => {
        if (pointer.current?.moved) finish(false);
        // The click that follows a movement must not select anything.
        setTimeout(() => (pointer.current = null));
      }}
      onPointerCancel={() => {
        pointer.current = null;
        finish(true);
      }}
      onClickCapture={(event) => {
        if (pointer.current?.moved) event.stopPropagation();
      }}
    >
      {items.map((item, index) => (
        <div
          key={item.id}
          role="row"
          data-row={item.id}
          aria-selected={item.id === selected}
          className={cx(
            "row",
            item.id === selected && "row-selected",
            drag?.id === item.id && "row-dragged",
            drag?.gap === index && "row-gap-before",
            drag?.gap === items.length && index === items.length - 1 && "row-gap-after",
          )}
          onPointerDown={(event) => onPointerDown(event, item)}
          onContextMenu={(event) => onMenu?.(event, item)}
        >
          {children(item, {
            selected: item.id === selected,
            main: { tabIndex: item.id === tabStop ? 0 : -1, "data-main": true },
          })}
        </div>
      ))}
    </div>
  );
}
