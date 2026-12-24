/** The volume at the upper end of a fader. Louder values can be entered as a number. */
export const FADER_TOP_DB = 6;
export const SILENT_DB = -100;
export const MAX_DB = 20;

/**
 * Position of a fader from 0 to 1. The gain grows with the third power, so that most of
 * the way is used for the loud part, where small differences matter.
 */
export function faderPosition(db: number): number {
  if (db <= SILENT_DB) return 0;
  return Math.min(1, 10 ** ((db - FADER_TOP_DB) / 60));
}

export function faderVolume(position: number): number {
  if (position <= 0.001) return SILENT_DB;
  const db = Math.max(SILENT_DB, 60 * Math.log10(position) + FADER_TOP_DB);
  // Makes the original volume easy to hit.
  return Math.abs(db) < 0.25 ? 0 : Math.round(db * 10) / 10;
}
