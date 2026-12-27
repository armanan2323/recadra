import { ChevronDown } from "lucide-react";
import {
  type ComponentProps,
  type KeyboardEvent,
  type ReactNode,
  createContext,
  useContext,
  useId,
  useState,
} from "react";
import { cx } from "../lib/cx";
import { withUnit, written } from "../lib/format";
import { t, unitText } from "../lib/text";

interface FieldInfo {
  id: string;
  describedBy: string | undefined;
  invalid: boolean;
}

const FieldContext = createContext<FieldInfo | null>(null);

/**
 * Connects a control with the label of its field. Controls with a label of their own are
 * further ones in the same field, so that label is not for them.
 */
const useField = (own?: string) => {
  const field = useContext(FieldContext);
  return {
    id: own === undefined ? field?.id : undefined,
    "aria-describedby": field?.describedBy,
    "aria-invalid": field?.invalid === true ? true : undefined,
  };
};

export interface FieldProps {
  label: string;
  hint?: ReactNode;
  error?: string | null;
  /** Puts the label above the control, for wide controls and narrow places. */
  stacked?: boolean;
  children: ReactNode;
}

export function Field({ label, hint, error, stacked = false, children }: FieldProps) {
  const id = useId();
  const noteId = `${id}-note`;
  const note = error ?? hint;
  return (
    <div className={cx("field", stacked && "field-stacked")}>
      <label htmlFor={id}>{label}</label>
      <div className="field-control">
        <FieldContext value={{ id, describedBy: note ? noteId : undefined, invalid: !!error }}>
          {children}
        </FieldContext>
        {note && (
          <div id={noteId} className={cx("field-note", !!error && "field-error")}>
            {note}
          </div>
        )}
      </div>
    </div>
  );
}

type TextInputProps = Omit<ComponentProps<"input">, "value" | "onChange"> & {
  value: string;
  onChange: (value: string) => void;
};

export function TextInput({ value, onChange, className, ...rest }: TextInputProps) {
  return (
    <input
      type="text"
      spellCheck={false}
      autoComplete="off"
      className={cx("input", className)}
      {...useField()}
      {...rest}
      value={value}
      onChange={(e) => onChange(e.target.value)}
    />
  );
}

type TextAreaProps = Omit<ComponentProps<"textarea">, "value" | "onChange"> & {
  value: string;
  onChange: (value: string) => void;
};

export function TextArea({ value, onChange, className, ...rest }: TextAreaProps) {
  return (
    <textarea
      spellCheck={false}
      className={cx("input input-area", className)}
      {...useField()}
      {...rest}
      value={value}
      onChange={(e) => onChange(e.target.value)}
    />
  );
}

/** Understands "1920", "59.94", "59,94" and "6 000". */
export function parseNumber(text: string, whole: boolean): number | null {
  const plain = text.trim().replace(/[\s\u00a0]/g, "").replace("−", "-");
  const cleaned = whole ? plain.replace(/[.,](?=\d{3}(\D|$))/g, "") : plain.replace(",", ".");
  if (!/^[+-]?(\d+\.?\d*|\.\d+)$/.test(cleaned)) return null;
  const value = Number(cleaned);
  return Number.isFinite(value) ? value : null;
}

export interface NumberInputProps {
  value: number;
  onChange: (value: number) => void;
  min: number;
  max: number;
  step?: number;
  /** Decimal places that are kept. */
  digits?: number;
  unit?: string;
  label?: string;
  disabled?: boolean;
  className?: string;
}

export function NumberInput({
  value,
  onChange,
  min,
  max,
  step = 1,
  digits = 0,
  unit,
  label,
  disabled,
  className,
}: NumberInputProps) {
  const field = useField(label);
  // The text while it is being edited.
  const [text, setText] = useState<string | null>(null);
  const kept = Number(value.toFixed(digits));
  const shown = written(kept);
  const typed = text === null ? value : parseNumber(text, digits === 0);
  const wrong = typed === null || typed < min || typed > max;
  const limit = (v: number) => Number(Math.min(max, Math.max(min, v)).toFixed(digits));

  const commit = () => {
    if (text !== null && typed !== null && limit(typed) !== kept) onChange(limit(typed));
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    const steps = { ArrowUp: 1, ArrowDown: -1, PageUp: 10, PageDown: -10 }[event.key];
    if (steps !== undefined) {
      event.preventDefault();
      const next = limit((typed ?? value) + steps * step * (event.shiftKey ? 10 : 1));
      setText(written(next));
      if (next !== value) onChange(next);
    } else if (event.key === "Enter") {
      commit();
      if (typed !== null) setText(written(limit(typed)));
    } else if (event.key === "Escape" && text !== null && text !== shown) {
      // The first press takes back the change, the next one closes the window.
      event.preventDefault();
      event.stopPropagation();
      setText(shown);
    }
  };
  return (
    <span className={cx("number", className)}>
      <input
        type="text"
        inputMode="decimal"
        spellCheck={false}
        autoComplete="off"
        className="input"
        {...field}
        aria-label={label}
        aria-invalid={wrong || field["aria-invalid"]}
        data-tip={wrong ? t("Between {min} and {max}", { min: written(min), max: written(max) }) : undefined}
        disabled={disabled}
        value={text ?? shown}
        onFocus={(e) => {
          setText(shown);
          e.target.select();
        }}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={onKeyDown}
        onBlur={() => {
          commit();
          setText(null);
        }}
      />
      {unit && <span className="unit">{unitText(unit)}</span>}
    </span>
  );
}

export interface SliderProps {
  value: number;
  onChange: (value: number) => void;
  min: number;
  max: number;
  step: number;
  label?: string;
  /** What screen readers say instead of the number. */
  valueText?: string;
  /** Value after a double click. */
  resetTo?: number;
  disabled?: boolean;
}

export function Slider({
  value,
  onChange,
  min,
  max,
  step,
  label,
  valueText,
  resetTo,
  disabled,
}: SliderProps) {
  const field = useField();
  const filled = ((Math.min(max, Math.max(min, value)) - min) / (max - min)) * 100;
  return (
    <input
      type="range"
      className="slider"
      {...(label ? { "aria-label": label } : field)}
      aria-valuetext={valueText}
      min={min}
      max={max}
      step={step}
      value={value}
      disabled={disabled}
      style={{ "--filled": `${filled}%` }}
      onChange={(e) => onChange(Number(e.target.value))}
      onDoubleClick={resetTo === undefined ? undefined : () => onChange(resetTo)}
    />
  );
}

/** A slider with a number next to it, for quick and for exact changes. */
export function SliderField({
  label,
  hint,
  factor = 1,
  unit,
  ...slider
}: Omit<SliderProps, "label" | "valueText"> & {
  label: string;
  hint?: ReactNode;
  unit?: string;
  factor?: number;
}) {
  const { value, onChange, min, max, step, disabled } = slider;
  const digits = Math.max(0, -Math.floor(Math.log10(step * factor)));
  const shown = (v: number) => Number((v * factor).toFixed(digits));
  return (
    <Field label={label} hint={hint}>
      <span className="slider-field">
        <Slider {...slider} valueText={unit ? withUnit(written(shown(value)), unit) : written(shown(value))} />
        <NumberInput
          label={label}
          value={shown(value)}
          onChange={(v) => onChange(v / factor)}
          min={shown(min)}
          max={shown(max)}
          step={step * factor}
          digits={digits}
          unit={unit}
          disabled={disabled}
        />
      </span>
    </Field>
  );
}

export interface Option<T extends string> {
  value: T;
  label: string;
  disabled?: boolean;
}

export interface SelectProps<T extends string> {
  value: T;
  options: Option<T>[];
  onChange: (value: T) => void;
  label?: string;
  disabled?: boolean;
}

export function Select<T extends string>({ value, options, onChange, label, disabled }: SelectProps<T>) {
  return (
    <span className="select">
      <select
        {...useField(label)}
        aria-label={label}
        value={value}
        disabled={disabled}
        onChange={(e) => {
          const chosen = options.find((o) => o.value === e.target.value);
          if (chosen) onChange(chosen.value);
        }}
      >
        {options.map((o) => (
          <option key={o.value} value={o.value} disabled={o.disabled}>
            {o.label}
          </option>
        ))}
      </select>
      <ChevronDown size={14} aria-hidden />
    </span>
  );
}

export interface ToggleProps {
  label: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  hint?: ReactNode;
  disabled?: boolean;
}

export function Toggle({ label, checked, onChange, hint, disabled }: ToggleProps) {
  const noteId = useId();
  return (
    <div className="toggle">
      <label>
        <input
          type="checkbox"
          role="switch"
          checked={checked}
          disabled={disabled}
          aria-describedby={hint ? noteId : undefined}
          onChange={(e) => onChange(e.target.checked)}
        />
        <span>{label}</span>
      </label>
      {hint && (
        <div id={noteId} className="field-note">
          {hint}
        </div>
      )}
    </div>
  );
}

/** A few choices next to each other. */
export function Segments<T extends string>({
  label,
  value,
  options,
  onChange,
  disabled,
}: {
  label: string;
  value: T;
  options: (Option<T> & { content?: ReactNode })[];
  onChange: (value: T) => void;
  disabled?: boolean;
}) {
  const name = useId();
  return (
    <div role="radiogroup" aria-label={label} className="segments">
      {options.map((o) => (
        <label key={o.value} data-tip={o.content ? o.label : undefined}>
          <input
            type="radio"
            name={name}
            checked={o.value === value}
            disabled={disabled === true || o.disabled}
            aria-label={o.label}
            onChange={() => onChange(o.value)}
          />
          <span>{o.content ?? o.label}</span>
        </label>
      ))}
    </div>
  );
}

const hex = (n: number) => Math.round(n).toString(16).padStart(2, "0");

/** Splits "#rrggbb" or "#rrggbbaa". */
export function splitColor(color: string): { rgb: string; alpha: number } {
  const alpha = color.length === 9 ? parseInt(color.slice(7), 16) / 255 : 1;
  return { rgb: color.slice(0, 7).toLowerCase(), alpha };
}

export const joinColor = (rgb: string, alpha: number): string =>
  alpha >= 1 ? rgb : `${rgb}${hex(alpha * 255)}`;

export function ColorInput({
  value,
  onChange,
  label,
  withAlpha = false,
}: {
  value: string;
  onChange: (color: string) => void;
  label: string;
  withAlpha?: boolean;
}) {
  const { rgb, alpha } = splitColor(value);
  const [text, setText] = useState<string | null>(null);
  const typed = /^#?([0-9a-f]{6})$/i.exec(text?.trim() ?? rgb)?.[1];
  return (
    <span className="color">
      <input
        type="color"
        {...useField()}
        aria-label={label}
        value={rgb}
        onChange={(e) => onChange(joinColor(e.target.value, alpha))}
      />
      <input
        type="text"
        className="input"
        spellCheck={false}
        aria-label={t("{label} as a hexadecimal number", { label })}
        aria-invalid={typed === undefined}
        value={text ?? rgb}
        onFocus={() => setText(rgb)}
        onChange={(e) => {
          setText(e.target.value);
          const digits = /^#?([0-9a-f]{6})$/i.exec(e.target.value.trim())?.[1];
          if (digits) onChange(joinColor(`#${digits.toLowerCase()}`, alpha));
        }}
        onBlur={() => setText(null)}
      />
      {withAlpha && (
        <NumberInput
          label={t("{label}: opacity", { label })}
          value={Math.round(alpha * 100)}
          onChange={(v) => onChange(joinColor(rgb, v / 100))}
          min={0}
          max={100}
          unit="%"
        />
      )}
    </span>
  );
}
