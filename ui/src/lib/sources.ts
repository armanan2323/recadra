import {
  AppWindow,
  AudioLines,
  Camera,
  Clapperboard,
  Gamepad2,
  Globe,
  Image,
  type LucideIcon,
  Mic,
  Monitor,
  Square,
  Type,
} from "lucide-react";
import type { Source } from "../bindings/Source";
import type { SourceKind } from "../bindings/SourceKind";
import type { SourceTypeId } from "../bindings/SourceTypeId";
import { SOURCE_DEFAULTS } from "../bindings/defaults";
import type { Plain } from "./text";

export interface SourceTypeInfo {
  label: Plain;
  /** Name of new sources, if the label is too long for the mixer. */
  name?: Plain;
  description: Plain;
  icon: LucideIcon;
  video: boolean;
  audio: boolean;
}

export const SOURCE_TYPES: Record<SourceTypeId, SourceTypeInfo> = {
  display: {
    label: "Display",
    description: "Everything that one monitor shows.",
    icon: Monitor,
    video: true,
    audio: false,
  },
  window: {
    label: "Window",
    description: "One window, even when others cover it.",
    icon: AppWindow,
    video: true,
    audio: false,
  },
  game: {
    label: "Game",
    description: "The program that fills the screen, or a certain game.",
    icon: Gamepad2,
    video: true,
    audio: false,
  },
  camera: {
    label: "Camera",
    description: "A webcam or capture card.",
    icon: Camera,
    video: true,
    audio: false,
  },
  image: {
    label: "Image",
    description: "A picture file such as a logo or background.",
    icon: Image,
    video: true,
    audio: false,
  },
  media: {
    label: "Media file",
    description: "A video or sound file.",
    icon: Clapperboard,
    video: true,
    audio: true,
  },
  text: {
    label: "Text",
    description: "A title or label with its own font and color.",
    icon: Type,
    video: true,
    audio: false,
  },
  color: {
    label: "Color",
    description: "An area with one color.",
    icon: Square,
    video: true,
    audio: false,
  },
  browser: {
    label: "Browser",
    description: "A web page, for example an overlay with alerts or chat.",
    icon: Globe,
    video: true,
    audio: false,
  },
  audio_input: {
    label: "Microphone",
    description: "A microphone or line input.",
    icon: Mic,
    video: false,
    audio: true,
  },
  audio_output: {
    label: "Desktop audio",
    name: "Desktop audio|name",
    description: "What you hear through speakers or headphones.",
    icon: AudioLines,
    video: false,
    audio: true,
  },
};

/** Types that can be added, in the order of the dialog. */
export const ADDABLE: SourceTypeId[] = [
  "display",
  "window",
  "game",
  "camera",
  "image",
  "media",
  "browser",
  "text",
  "color",
  "audio_input",
  "audio_output",
];

export type KindOf<T extends SourceTypeId> = Extract<SourceKind, { type: T }>;
export type SettingsOf<T extends SourceTypeId> = KindOf<T>["settings"];

/** Settings of a new source. */
export function defaultKind(type: SourceTypeId): SourceKind {
  const kind = SOURCE_DEFAULTS.find((k) => k.type === type);
  if (!kind) throw new Error(`There are no default settings for ${type}.`);
  return structuredClone(kind);
}

/** The type and settings of a source without the rest. */
export const kindOf = (source: Source): SourceKind =>
  ({ type: source.type, settings: source.settings }) as SourceKind;

export const hasAudio = (source: Source): boolean => SOURCE_TYPES[source.type].audio;
export const hasVideo = (source: Source): boolean => SOURCE_TYPES[source.type].video;
