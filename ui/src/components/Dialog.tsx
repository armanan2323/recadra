import { X } from "lucide-react";
import { type ReactNode, useEffect, useId, useLayoutEffect, useRef } from "react";
import { cx } from "../lib/cx";
import { t } from "../lib/text";
import { IconButton } from "./Button";

const FOCUSABLE =
  "input:not(:disabled), select:not(:disabled), textarea:not(:disabled), " +
  // Tabs that are not selected can only be reached with the arrow keys.
  'button:not(:disabled, [tabindex="-1"])';

export interface DialogProps {
  title: string;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  className?: string;
  /** Messages that need an answer. */
  alert?: boolean;
  /** Keeps the window open while something is being completed. */
  locked?: boolean;
}

/** The focus before a window that disappears, for the window that takes its place. */
let handover: Element | null = null;

/**
 * A window above the others. Everything below it is made inert by the parent, so the
 * focus stays inside. Mark the control for the first focus with `data-autofocus`.
 */
export function Dialog({
  title,
  onClose,
  children,
  footer,
  className,
  alert = false,
  locked = false,
}: DialogProps) {
  const box = useRef<HTMLDivElement>(null);
  const id = useId();
  const before = useRef<Element | null>(null);
  // Before the window can be seen, or it would take the focus from someone who is typing.
  useLayoutEffect(() => {
    const now = handover ?? document.activeElement;
    if (!box.current?.contains(now)) before.current = now;
    const first =
      box.current?.querySelector<HTMLElement>("[data-autofocus]") ??
      box.current?.querySelector<HTMLElement>(`.dialog-body :is(${FOCUSABLE})`) ??
      box.current;
    first?.focus();
    return () => {
      handover = before.current;
    };
  }, []);
  // After the page below can be used again, unless another window has the focus by now.
  useEffect(
    () => () => {
      handover = null;
      const nowhere = document.activeElement === null || document.activeElement === document.body;
      if (nowhere && before.current instanceof HTMLElement && before.current.isConnected) {
        before.current.focus();
      }
    },
    [],
  );
  // For the whole page, because the focus is nowhere after the pressed button was disabled.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const below = box.current?.closest("[inert]");
      if (event.key !== "Escape" || event.defaultPrevented || below || locked) return;
      // The window below must not close, too.
      event.preventDefault();
      onClose();
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [locked, onClose]);
  return (
    <div className="backdrop">
      <div
        ref={box}
        role={alert ? "alertdialog" : "dialog"}
        aria-modal="true"
        aria-labelledby={id}
        aria-describedby={alert ? `${id}-text` : undefined}
        tabIndex={-1}
        className={cx("dialog", className)}
      >
        <header className="dialog-head">
          <h2 id={id}>{title}</h2>
          {!alert && !locked && <IconButton icon={X} label={t("Close")} onClick={onClose} />}
        </header>
        <div id={`${id}-text`} className="dialog-body">
          {children}
        </div>
        {footer && <footer className="dialog-foot">{footer}</footer>}
      </div>
    </div>
  );
}
