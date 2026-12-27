import type { FrameRate } from "../bindings/FrameRate";
import type { Size } from "../bindings/Size";
import type { COUNTED } from "../texts/russian";
import { counted, locale, t, unitText } from "./text";

/** A number with a fixed number of decimal places. */
export const number = (value: number, digits: number): string =>
  value.toLocaleString(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits });

/** A number for a field in which it can be changed, without marks between thousands. */
export const written = (value: number): string =>
  value.toLocaleString(locale(), {
    useGrouping: false,
    maximumFractionDigits: 20,
    signDisplay: "negative",
  });

/** A number and its unit, which stay on the same line. */
export const withUnit = (value: string | number, unit: string): string =>
  `${value}\u00a0${unitText(unit)}`;

/** 3723000 becomes "1:02:03". */
export function duration(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const [h, m, s] = [Math.floor(total / 3600), Math.floor(total / 60) % 60, total % 60];
  const two = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${two(m)}:${two(s)}`;
}

/** A short time where there is little room: "45 s" or "1:30 min". */
export const seconds = (value: number): string =>
  value < 60
    ? withUnit(value, "s")
    : withUnit(`${Math.floor(value / 60)}:${String(value % 60).padStart(2, "0")}`, "min");

/** Roughly how long something lasts, such as "about 3 hours". */
export function roughTime(seconds: number): string {
  if (seconds < 90) return t("about 1 minute");
  const minutes = Math.round(seconds / 60);
  if (minutes < 90) return t("about {minutes} minutes", { minutes });
  const hours = Math.round(minutes / 60);
  return hours > 99 ? t("more than 99 hours") : t("about {hours} hours", { hours });
}

export function bytes(value: number): string {
  if (value < 1000) return withUnit(Math.round(value), "bytes");
  const units = ["KB", "MB", "GB", "TB"];
  let unit = -1;
  let rest = value;
  do {
    rest /= 1024;
    unit += 1;
  } while (rest >= 1000 && unit < units.length - 1);
  return withUnit(number(rest, rest < 10 ? 2 : rest < 100 ? 1 : 0), units[unit] ?? "");
}

export function kbps(value: number): string {
  return value >= 10_000
    ? withUnit(number(value / 1000, 1), "Mbit/s")
    : withUnit(number(value, 0), "kbit/s");
}

/** Volume, where everything below -99 is silence. */
export const decibels = (db: number): string =>
  db <= -99
    ? t("Off")
    : withUnit(`${db > 0 ? "+" : db < 0 ? "−" : ""}${number(Math.abs(db), 1)}`, "dB");

export const percent = (value: number): string => `${number(value, value < 10 ? 1 : 0)}%`;

export const size = (value: Size): string => `${value.width} × ${value.height}`;

export function fps(rate: FrameRate): string {
  const value = rate.num / rate.den;
  return number(value, Number.isInteger(value) ? 0 : 2);
}

/** The name of a file without its folder. */
export const fileName = (path: string): string => path.split(/[\\/]/).pop() ?? path;

/** Local time as "2026-12-24 14:44", like in the names of recordings. */
export function dateTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  const two = (n: number) => String(n).padStart(2, "0");
  const day = [date.getFullYear(), two(date.getMonth() + 1), two(date.getDate())].join("-");
  return `${day} ${two(date.getHours())}:${two(date.getMinutes())}`;
}

/** "1 source", "2 sources" */
export const count = (n: number, what: keyof typeof COUNTED): string =>
  `${number(n, 0)}\u00a0${counted(n, what)}`;
