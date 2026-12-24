import { Check, ChevronRight, type LucideIcon } from "lucide-react";
import {
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { create } from "zustand";
import { cx } from "../lib/cx";
import { shownCombo } from "../lib/keys";
import { Button, type ButtonProps, IconButton, type IconButtonProps } from "./Button";

export interface MenuItem {
  label: string;
  icon?: LucideIcon;
  keys?: string;
  /** Shows a check mark for choices. */
  checked?: boolean;
  disabled?: boolean;
  danger?: boolean;
  run?: () => void;
  items?: MenuEntry[];
}

export type MenuEntry = MenuItem | "line";

interface MenuRequest {
  label: string;
  entries: MenuEntry[];
  /** Area that the menu opens next to. A single point for context menus. */
  anchor: DOMRect;
  align: "start" | "end";
  owner: HTMLElement | null;
  /** Moves to the menu next to this one. */
  step?: (direction: 1 | -1) => void;
  /** Focuses the first entry, for menus opened with a key. */
  focusFirst: boolean;
}

export const useMenu = create<{ menu: MenuRequest | null }>(() => ({ menu: null }));

export const openMenu = (menu: MenuRequest): void => useMenu.setState({ menu });

export function closeMenu(returnFocus = false): void {
  const { menu } = useMenu.getState();
  useMenu.setState({ menu: null });
  if (returnFocus) menu?.owner?.focus();
}

/** Opens a menu at the pointer, or next to the control when a key was used. */
export function openContextMenu(event: MouseEvent, label: string, entries: MenuEntry[]): void {
  event.preventDefault();
  event.stopPropagation();
  const target = event.currentTarget;
  const byKey = event.clientX === 0 && event.clientY === 0;
  const owner = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  openMenu({
    label,
    entries,
    anchor: byKey ? target.getBoundingClientRect() : new DOMRect(event.clientX, event.clientY, 0, 0),
    align: "start",
    owner,
    focusFirst: byKey,
  });
}

const MARGIN = 6;

/** Keeps the menu inside the window. */
function positionBelow(menu: HTMLElement, anchor: DOMRect, align: "start" | "end"): void {
  const { offsetWidth: width, offsetHeight: height } = menu;
  const [vw, vh] = [window.innerWidth, window.innerHeight];
  const x = align === "start" ? anchor.left : anchor.right - width;
  const below = anchor.bottom + (anchor.height > 0 ? 2 : 0);
  const fits = below + height <= vh - MARGIN;
  const above = anchor.top - height - 2;
  const y = fits || above < MARGIN ? below : above;
  menu.style.left = `${Math.max(MARGIN, Math.min(x, vw - width - MARGIN))}px`;
  menu.style.top = `${Math.max(MARGIN, Math.min(y, vh - height - MARGIN))}px`;
}

function positionBeside(menu: HTMLElement, anchor: DOMRect): void {
  const { offsetWidth: width, offsetHeight: height } = menu;
  const right = anchor.right - 2;
  const x = right + width <= window.innerWidth - MARGIN ? right : anchor.left - width + 2;
  menu.style.left = `${Math.max(MARGIN, x)}px`;
  menu.style.top = `${Math.max(MARGIN, Math.min(anchor.top - 5, window.innerHeight - height - MARGIN))}px`;
}

const itemsOf = (menu: HTMLElement | null): HTMLElement[] =>
  [...(menu?.querySelectorAll<HTMLElement>(":scope > [role^=menuitem]") ?? [])].filter(
    (item) => item.getAttribute("aria-disabled") !== "true",
  );

function MenuList({
  label,
  entries,
  place,
  focusFirst,
  onLeft,
  onRight,
}: {
  label: string;
  entries: MenuEntry[];
  place: (menu: HTMLElement) => void;
  focusFirst: boolean;
  onLeft: () => void;
  onRight: () => void;
}) {
  const list = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState<{ index: number; anchor: DOMRect; byKey: boolean } | null>(null);
  const typed = useRef({ text: "", at: 0 });

  useLayoutEffect(() => {
    if (list.current) place(list.current);
  }, [place]);
  useEffect(() => {
    if (focusFirst) itemsOf(list.current)[0]?.focus();
    else list.current?.focus();
  }, [focusFirst]);

  const focused = () => itemsOf(list.current).findIndex((i) => i === document.activeElement);
  const focusAt = (index: number) => {
    const items = itemsOf(list.current);
    items[(index + items.length) % items.length]?.focus();
  };
  const choose = (item: MenuItem, index: number, target: HTMLElement, byKey: boolean) => {
    if (item.disabled) return;
    if (item.items) {
      setOpen({ index, anchor: target.getBoundingClientRect(), byKey });
    } else {
      closeMenu(true);
      item.run?.();
    }
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    // Submenus handle their own keys.
    event.stopPropagation();
    const index = focused();
    const handled = () => event.preventDefault();
    if (event.key === "ArrowDown") {
      handled();
      focusAt(index + 1);
    } else if (event.key === "ArrowUp") {
      handled();
      focusAt(index < 0 ? -1 : index - 1);
    } else if (event.key === "Home") {
      handled();
      focusAt(0);
    } else if (event.key === "End") {
      handled();
      focusAt(-1);
    } else if (event.key === "ArrowLeft") {
      handled();
      onLeft();
    } else if (event.key === "ArrowRight") {
      handled();
      const current = document.activeElement;
      if (current instanceof HTMLElement && current.getAttribute("aria-haspopup")) current.click();
      else onRight();
    } else if (event.key === "Escape") {
      handled();
      closeMenu(true);
    } else if (event.key === "Tab") {
      closeMenu(true);
    } else if (event.key.length === 1 && /\S/.test(event.key)) {
      handled();
      const now = performance.now();
      const text = (now - typed.current.at < 700 ? typed.current.text : "") + event.key.toLowerCase();
      typed.current = { text, at: now };
      const items = itemsOf(list.current);
      const from = text.length === 1 ? index + 1 : Math.max(0, index);
      const ordered = [...items.slice(from), ...items.slice(0, from)];
      ordered.find((i) => i.textContent.trim().toLowerCase().startsWith(text))?.focus();
    }
  };

  const submenu = open ? entries[open.index] : undefined;
  return (
    <>
      <div ref={list} role="menu" aria-label={label} tabIndex={-1} className="menu" onKeyDown={onKeyDown}>
        {entries.map((entry, index) => {
          if (entry === "line") return <div key={index} role="separator" className="menu-line" />;
          const Icon = entry.icon;
          const isChoice = entry.checked !== undefined;
          return (
            <button
              key={index}
              type="button"
              role={isChoice ? "menuitemcheckbox" : "menuitem"}
              aria-checked={entry.checked}
              aria-disabled={entry.disabled}
              aria-haspopup={entry.items ? "menu" : undefined}
              aria-expanded={entry.items ? open?.index === index : undefined}
              tabIndex={-1}
              className={cx("menu-item", entry.danger && "menu-danger")}
              onPointerMove={(e) => {
                if (document.activeElement !== e.currentTarget && !entry.disabled) {
                  e.currentTarget.focus();
                }
                if (open?.index !== index) {
                  if (entry.items && !entry.disabled) choose(entry, index, e.currentTarget, false);
                  else if (open) setOpen(null);
                }
              }}
              onClick={(e) => choose(entry, index, e.currentTarget, e.detail === 0)}
            >
              <span className="menu-mark">
                {isChoice ? entry.checked && <Check size={14} /> : Icon && <Icon size={14} />}
              </span>
              <span className="menu-label">{entry.label}</span>
              {entry.keys && <kbd>{shownCombo(entry.keys)}</kbd>}
              {entry.items && <ChevronRight size={14} aria-hidden />}
            </button>
          );
        })}
      </div>
      {open && submenu && submenu !== "line" && submenu.items && (
        <Submenu
          key={open.index}
          label={submenu.label}
          entries={submenu.items}
          anchor={open.anchor}
          focusFirst={open.byKey}
          onBack={() => {
            setOpen(null);
            itemsOf(list.current)
              .find((i) => i.getAttribute("aria-expanded") === "true")
              ?.focus();
          }}
        />
      )}
    </>
  );
}

function Submenu({
  label,
  entries,
  anchor,
  focusFirst,
  onBack,
}: {
  label: string;
  entries: MenuEntry[];
  anchor: DOMRect;
  focusFirst: boolean;
  onBack: () => void;
}) {
  const [place] = useState(() => (menu: HTMLElement) => positionBeside(menu, anchor));
  return (
    <MenuList
      label={label}
      entries={entries}
      place={place}
      focusFirst={focusFirst}
      onLeft={onBack}
      onRight={() => undefined}
    />
  );
}

function OpenMenu({ menu }: { menu: MenuRequest }) {
  const area = useRef<HTMLDivElement>(null);
  const [place] = useState(() => (el: HTMLElement) => positionBelow(el, menu.anchor, menu.align));
  useEffect(() => {
    const outside = (event: Event) => {
      const target = event.target instanceof Node ? event.target : null;
      if (area.current?.contains(target) || menu.owner?.contains(target)) return;
      closeMenu();
    };
    const close = () => closeMenu();
    document.addEventListener("pointerdown", outside, true);
    window.addEventListener("resize", close);
    window.addEventListener("blur", close);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("resize", close);
      window.removeEventListener("blur", close);
    };
  }, [menu.owner]);
  return (
    <div ref={area} className="menu-area" onContextMenu={(e) => e.preventDefault()}>
      <MenuList
        label={menu.label}
        entries={menu.entries}
        place={place}
        focusFirst={menu.focusFirst}
        onLeft={() => menu.step?.(-1)}
        onRight={() => menu.step?.(1)}
      />
    </div>
  );
}

let shownMenus = 0;
const menuKeys = new WeakMap<MenuRequest, number>();
function keyOf(menu: MenuRequest): number {
  const known = menuKeys.get(menu);
  if (known !== undefined) return known;
  shownMenus += 1;
  menuKeys.set(menu, shownMenus);
  return shownMenus;
}

/** Shows the open menu above everything else. */
export function MenuLayer() {
  const menu = useMenu((s) => s.menu);
  return menu && <OpenMenu key={keyOf(menu)} menu={menu} />;
}

interface MenuTrigger {
  entries: () => MenuEntry[];
  menuLabel: string;
  align?: "start" | "end";
}

function useMenuTrigger({ entries, menuLabel, align = "start" }: MenuTrigger) {
  const [button, setButton] = useState<HTMLButtonElement | null>(null);
  const expanded = useMenu((s) => s.menu !== null && s.menu.owner === button && button !== null);
  const open = (target: HTMLElement, focusFirst: boolean) =>
    openMenu({
      label: menuLabel,
      entries: entries(),
      anchor: target.getBoundingClientRect(),
      align,
      owner: target,
      focusFirst,
    });
  return {
    ref: setButton,
    "aria-haspopup": "menu" as const,
    "aria-expanded": expanded,
    onClick: (event: MouseEvent<HTMLButtonElement>) => {
      if (expanded) closeMenu(true);
      else open(event.currentTarget, event.detail === 0);
    },
    onKeyDown: (event: KeyboardEvent<HTMLButtonElement>) => {
      if (event.key === "ArrowDown" && !expanded) {
        event.preventDefault();
        event.stopPropagation();
        open(event.currentTarget, true);
      }
    },
  };
}

/** A button that opens a menu. */
export function MenuButton({
  entries,
  menuLabel,
  align,
  children,
  ...button
}: Omit<ButtonProps, "ref"> & MenuTrigger & { children: ReactNode }) {
  return (
    <Button {...button} {...useMenuTrigger({ entries, menuLabel, align })}>
      {children}
    </Button>
  );
}

export function MenuIconButton({
  entries,
  menuLabel,
  align,
  ...button
}: Omit<IconButtonProps, "ref"> & MenuTrigger) {
  return <IconButton {...button} {...useMenuTrigger({ entries, menuLabel, align })} />;
}
