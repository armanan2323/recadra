import { useEffect, useRef, useState } from "react";

/** Changes a name in place. Enter or leaving the field keeps it, Escape does not. */
export function NameInput({
  value,
  label,
  onDone,
}: {
  value: string;
  label: string;
  /** Receives the new name, or nothing if it stays as it was. */
  onDone: (name: string | null) => void;
}) {
  const [text, setText] = useState(value);
  const input = useRef<HTMLInputElement>(null);
  const done = useRef(false);
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);
  const finish = (keep: boolean) => {
    if (done.current) return;
    done.current = true;
    const name = text.trim();
    onDone(keep && name && name !== value ? name : null);
  };
  return (
    <input
      ref={input}
      type="text"
      className="input name-input"
      aria-label={label}
      maxLength={120}
      spellCheck={false}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") finish(true);
        else if (e.key === "Escape") finish(false);
      }}
      onBlur={() => finish(true)}
    />
  );
}
