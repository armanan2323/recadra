import { useEffect, useLayoutEffect, useRef, useState } from "react";

const DELAY_MS = 450;

/** Shows the text of `data-tip` for the control under the pointer or with the focus. */
export function Tooltips() {
  const [tip, setTip] = useState<{ text: string; anchor: DOMRect } | null>(null);
  const bubble = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let current: Element | null = null;
    const hide = () => {
      clearTimeout(timer);
      current = null;
      setTip(null);
    };
    const show = (target: EventTarget | null) => {
      const owner = target instanceof Element ? target.closest("[data-tip]") : null;
      if (owner === current) return;
      hide();
      current = owner;
      if (!owner) return;
      timer = setTimeout(() => {
        const text = owner.getAttribute("data-tip");
        if (text && owner.isConnected) setTip({ text, anchor: owner.getBoundingClientRect() });
      }, DELAY_MS);
    };
    const over = (event: PointerEvent) => show(event.target);
    const focus = (event: FocusEvent) => {
      if (event.target instanceof Element && event.target.matches(":focus-visible")) {
        show(event.target);
      }
    };
    document.addEventListener("pointerover", over);
    document.addEventListener("focusin", focus);
    document.addEventListener("focusout", hide);
    document.addEventListener("pointerdown", hide, true);
    document.addEventListener("keydown", hide, true);
    window.addEventListener("blur", hide);
    document.addEventListener("scroll", hide, true);
    return () => {
      hide();
      document.removeEventListener("pointerover", over);
      document.removeEventListener("focusin", focus);
      document.removeEventListener("focusout", hide);
      document.removeEventListener("pointerdown", hide, true);
      document.removeEventListener("keydown", hide, true);
      window.removeEventListener("blur", hide);
      document.removeEventListener("scroll", hide, true);
    };
  }, []);

  useLayoutEffect(() => {
    const el = bubble.current;
    if (!el || !tip) return;
    const { anchor } = tip;
    const x = anchor.left + anchor.width / 2 - el.offsetWidth / 2;
    const below = anchor.bottom + 6;
    const fits = below + el.offsetHeight <= window.innerHeight - 4;
    el.style.left = `${Math.max(4, Math.min(x, window.innerWidth - el.offsetWidth - 4))}px`;
    el.style.top = `${fits ? below : anchor.top - el.offsetHeight - 6}px`;
  }, [tip]);

  // The same text is already the name of the control for screen readers.
  return (
    tip && (
      <div ref={bubble} className="tooltip" aria-hidden>
        {tip.text}
      </div>
    )
  );
}
