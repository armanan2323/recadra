import type { LucideIcon } from "lucide-react";
import type { ComponentProps } from "react";
import { cx } from "../lib/cx";
import { shownCombo } from "../lib/keys";

export interface ButtonProps extends ComponentProps<"button"> {
  kind?: "plain" | "primary" | "danger" | "quiet";
  icon?: LucideIcon;
  tip?: string;
}

export function Button({ kind = "plain", icon: Icon, tip, children, className, ...rest }: ButtonProps) {
  return (
    <button type="button" className={cx("button", `button-${kind}`, className)} data-tip={tip} {...rest}>
      {Icon && <Icon size={15} aria-hidden />}
      {children}
    </button>
  );
}

export interface IconButtonProps extends Omit<ComponentProps<"button">, "children"> {
  icon: LucideIcon;
  /** Says what the button does. Shown when the pointer rests on it. */
  label: string;
  /** Key combination for the same action. */
  keys?: string;
  size?: number;
}

export function IconButton({ icon: Icon, label, keys, size = 16, className, ...rest }: IconButtonProps) {
  return (
    <button
      type="button"
      className={cx("icon-button", className)}
      aria-label={label}
      data-tip={keys ? `${label} (${shownCombo(keys)})` : label}
      {...rest}
    >
      <Icon size={size} aria-hidden />
    </button>
  );
}
