import type { Profile } from "../bindings/Profile";
import { currentScene } from "../state/actions";
import { t } from "./text";

/** Shows how a pattern for file names turns out. The application makes the real names. */
export function exampleName(template: string, profile: Profile): { name: string } | { problem: string } {
  const now = new Date();
  const two = (n: number) => String(n).padStart(2, "0");
  const [year, month, day] = [String(now.getFullYear()), two(now.getMonth() + 1), two(now.getDate())];
  const [hour, minute, second] = [two(now.getHours()), two(now.getMinutes()), two(now.getSeconds())];
  const size = profile.recording.size ?? profile.video.output;
  const rate = profile.video.fps.num / profile.video.fps.den;
  const fields: Partial<Record<string, string>> = {
    year,
    month,
    day,
    hour,
    minute,
    second,
    date: `${year}-${month}-${day}`,
    time: `${hour}-${minute}-${second}`,
    scene: currentScene()?.name ?? "",
    profile: profile.name,
    resolution: `${size.width}x${size.height}`,
    fps: Number.isInteger(rate) ? String(rate) : rate.toFixed(2),
  };
  if (!template.trim()) return { problem: t("Enter a file name pattern.") };
  const unknown: string[] = [];
  const name = template.replace(/\{([^{}]*)\}/g, (_, field: string) => {
    const value = fields[field];
    if (value === undefined) unknown.push(field);
    return value ?? "";
  });
  if (unknown[0] !== undefined) return { problem: t("There is no field {field}.", { field: `{${unknown[0]}}` }) };
  if (/[{}]/.test(name)) return { problem: t("A curly bracket has no counterpart.") };
  return { name: name.trim().replace(/[<>:"/\\|?*]/g, "_") };
}
