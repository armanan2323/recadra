/** Choosing a part of a recording. All times are in milliseconds. */
import type { Size } from "../bindings/Size";

export interface Span {
  start: number;
  end: number;
}

/** The handles of anything shorter would lie on top of each other. */
const SHORTEST = 100;
const SHORTEST_VIEW = 2000;

/** Longer recordings are rarely wanted as a whole. */
const WHOLE = 60_000;
const FIRST = 30_000;

/** Width of a vertical picture for its height. */
const TALL = 9 / 16;

/** YouTube shows longer vertical videos as normal ones. */
export const SHORTS_LIMIT = 180_000;

const limit = (value: number, min: number, max: number) =>
  Math.max(min, Math.min(Math.max(min, max), value));

export const lengthOf = (span: Span): number => span.end - span.start;

export const firstPart = (duration: number): Span => ({
  start: 0,
  end: duration <= WHOLE ? duration : FIRST,
});

/** A start behind the end takes the end along, so that the length stays. */
export function withStart(part: Span, start: number, duration: number): Span {
  const from = Math.round(limit(start, 0, duration - SHORTEST));
  if (from <= part.end - SHORTEST) return { start: from, end: part.end };
  return { start: from, end: Math.min(duration, from + lengthOf(part)) };
}

export function withEnd(part: Span, end: number, duration: number): Span {
  const to = Math.round(limit(end, SHORTEST, duration));
  if (to >= part.start + SHORTEST) return { start: part.start, end: to };
  return { start: Math.max(0, to - lengthOf(part)), end: to };
}

const placed = (start: number, length: number, duration: number): Span => {
  const from = limit(start, 0, duration - length);
  return { start: from, end: from + length };
};

/** Shows more or less of the recording. The time `around` stays where it is. */
export function zoomed(view: Span, factor: number, around: number, duration: number): Span {
  const length = Math.min(duration, Math.max(SHORTEST_VIEW, lengthOf(view) * factor));
  const share = (around - view.start) / lengthOf(view);
  return placed(around - share * length, length, duration);
}

export const moved = (view: Span, by: number, duration: number): Span =>
  placed(view.start + by, lengthOf(view), duration);

/** Moves the view no further than needed to see a time. */
export function revealed(view: Span, time: number, duration: number): Span {
  if (time < view.start) return placed(time, lengthOf(view), duration);
  if (time > view.end) return placed(time - lengthOf(view), lengthOf(view), duration);
  return view;
}

/** Where a time lies in the view, from 0 to 1. Outside it is less or more. */
export const shareOf = (view: Span, time: number): number => (time - view.start) / lengthOf(view);

/** The part of a picture that a vertical clip shows, as shares of its width and height. */
export interface Crop {
  /** The direction in which it can be moved. */
  axis: "x" | "y";
  left: number;
  top: number;
  width: number;
  height: number;
}

export function cropOf(picture: Size, position: number): Crop {
  const aspect = picture.width / picture.height;
  if (aspect >= TALL) {
    const width = TALL / aspect;
    return { axis: "x", left: (1 - width) * position, top: 0, width, height: 1 };
  }
  const height = aspect / TALL;
  return { axis: "y", left: 0, top: (1 - height) * position, width: 1, height };
}

/** 83450 becomes "1:23.45". */
export function preciseTime(ms: number): string {
  const total = Math.max(0, Math.round(ms / 10));
  const [hours, minutes] = [Math.floor(total / 360_000), Math.floor(total / 6000) % 60];
  const two = (n: number) => String(n).padStart(2, "0");
  const rest = `${two(Math.floor(total / 100) % 60)}.${two(total % 100)}`;
  return hours > 0 ? `${hours}:${two(minutes)}:${rest}` : `${minutes}:${rest}`;
}

/** Understands "1:02:03.5", "1:23,45" and "83.4". */
export function parseTime(text: string): number | null {
  const match = /^(?:(?:(\d+):)?(\d+):)?(\d+(?:[.,]\d*)?)$/.exec(text.trim());
  if (!match) return null;
  const [, hours = "0", minutes = "0", seconds = "0"] = match;
  const rest = Number(seconds.replace(",", "."));
  return Math.round((Number(hours) * 3600 + Number(minutes) * 60 + rest) * 1000);
}

// Recordings are not files of this page. The application hands them out by their id.
const ADDRESS = "http://recording.localhost";

export const videoAddress = (recording: string): string => `${ADDRESS}/${recording}`;

/** A single picture. An exact one takes longer, others can be some seconds older. */
export const pictureAddress = (
  recording: string,
  time: number,
  height: number,
  exact = false,
): string =>
  `${ADDRESS}/${recording}?at=${Math.max(0, Math.round(time))}&height=${height}${exact ? "&exact=1" : ""}`;
