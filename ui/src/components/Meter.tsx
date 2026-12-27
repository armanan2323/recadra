import { useEffect, useRef } from "react";
import type { Level } from "../bindings/Level";
import type { LevelReport } from "../bindings/LevelReport";
import { t } from "../lib/text";
import { onLevels } from "../state/status";
import { useTheme } from "../state/theme";

const FLOOR_DB = -60;
/** Colors change where OBS and most hardware change them, too. */
const ZONES = [
  { from: FLOOR_DB, to: -20, color: "--meter-low" },
  { from: -20, to: -9, color: "--meter-mid" },
  { from: -9, to: 0, color: "--meter-high" },
];
const TICKS = [0, -10, -20, -30, -40, -50, -60];
const FALL_DB_PER_S = 26;
const HOLD_MS = 1500;
const CLIP_MS = 2500;

interface Channel {
  peak: number;
  rms: number;
  held: number;
  heldAt: number;
}

/** Reads the channels of one source or track from a report. */
export type PickLevels = (
  report: LevelReport,
) => { channels: Level[]; clipped: boolean } | undefined;

const share = (db: number) => Math.min(1, Math.max(0, 1 - db / FLOOR_DB));

/**
 * A level meter with peak, average and held peak for every channel. It draws on its
 * own, because React would be too slow for this many changes.
 */
export function Meter({
  label,
  pick,
  scale = false,
}: {
  label: string;
  /** Must stay the same function between renders. */
  pick: PickLevels;
  /** Shows decibels next to the bars. */
  scale?: boolean;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const theme = useTheme();
  useEffect(() => {
    const element = canvas.current;
    const context = element?.getContext("2d");
    if (!element || !context) return;
    const style = getComputedStyle(element);
    const color = (name: string) => style.getPropertyValue(name);
    const colors = {
      zones: ZONES.map((z) => color(z.color)),
      track: color("--meter-track"),
      held: color("--text"),
      text: color("--text-3"),
      clip: color("--tally"),
    };
    const channels: Channel[] = [];
    let clippedAt = -Infinity;
    let last = performance.now();
    let told = 0;

    const draw = (now: number) => {
      const ratio = window.devicePixelRatio;
      const width = Math.round(element.clientWidth * ratio);
      const height = Math.round(element.clientHeight * ratio);
      if (element.width !== width) element.width = width;
      if (element.height !== height) element.height = height;
      context.clearRect(0, 0, width, height);
      const count = Math.max(1, channels.length);
      const labels = scale ? 20 * ratio : 0;
      const gap = Math.round(2 * ratio);
      const bar = Math.max(2, Math.floor((width - labels - gap * (count - 1)) / count));
      const clip = Math.round(4 * ratio);
      const top = clip + gap;
      const long = height - top;
      const y = (db: number) => top + long * (1 - share(db));
      for (let n = 0; n < count; n += 1) {
        const x = n * (bar + gap);
        const channel = channels[n];
        context.fillStyle = now - clippedAt < CLIP_MS ? colors.clip : colors.track;
        context.fillRect(x, 0, bar, clip);
        context.fillStyle = colors.track;
        context.fillRect(x, top, bar, long);
        if (!channel) continue;
        ZONES.forEach((zone, index) => {
          context.fillStyle = colors.zones[index] ?? "";
          // The average is solid, the peak above it lighter.
          for (const [level, alpha] of [
            [channel.peak, 0.45],
            [channel.rms, 1],
          ] as const) {
            const end = Math.min(level, zone.to);
            if (end <= zone.from) continue;
            context.globalAlpha = alpha;
            context.fillRect(x, y(end), bar, y(zone.from) - y(end));
          }
          context.globalAlpha = 1;
        });
        if (channel.held > FLOOR_DB) {
          context.fillStyle = colors.held;
          context.fillRect(x, Math.min(height - ratio, y(channel.held)), bar, Math.ceil(ratio));
        }
      }
      if (scale) {
        context.fillStyle = colors.text;
        context.font = `${Math.round(9.5 * ratio)}px "Segoe UI Variable Small", "Segoe UI", sans-serif`;
        context.textBaseline = "middle";
        const size = 11 * ratio;
        const every = (long / 6) < size ? 2 : 1;
        TICKS.filter((_, i) => i % every === 0).forEach((db) => {
          const at = Math.min(height - size / 2, Math.max(top + size / 2 - 2 * ratio, y(db)));
          context.fillText(String(-db), width - labels + 5 * ratio, at);
        });
      }
    };

    const update = (report: LevelReport) => {
      const levels = pick(report);
      const now = performance.now();
      const fall = ((now - last) / 1000) * FALL_DB_PER_S;
      last = now;
      channels.length = levels?.channels.length ?? 0;
      levels?.channels.forEach((level, n) => {
        const before = channels[n];
        const peak = Math.max(level.peak, (before?.peak ?? -100) - fall);
        const holds = before && before.held > peak && now - before.heldAt < HOLD_MS;
        channels[n] = {
          peak,
          rms: level.rms,
          held: holds ? before.held : peak,
          heldAt: holds ? before.heldAt : now,
        };
      });
      if (levels?.clipped) clippedAt = now;
      draw(now);
      if (now - told > 1000) {
        told = now;
        const loudest = Math.max(-100, ...channels.map((c) => c.peak));
        element.setAttribute("aria-valuenow", String(Math.max(FLOOR_DB, Math.round(loudest))));
        element.setAttribute(
          "aria-valuetext",
          loudest <= FLOOR_DB ? t("Silent") : t("{level} decibels", { level: Math.round(loudest) }),
        );
      }
    };
    draw(last);
    return onLevels(update);
  }, [pick, scale, theme]);
  return (
    <canvas
      ref={canvas}
      className="meter"
      role="meter"
      aria-label={label}
      aria-valuemin={FLOOR_DB}
      aria-valuemax={0}
      aria-valuenow={FLOOR_DB}
    />
  );
}
