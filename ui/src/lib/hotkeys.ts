import type { HotkeyAction } from "../bindings/HotkeyAction";
import type { SceneCollection } from "../bindings/SceneCollection";
import { hasAudio } from "./sources";

export interface ActionInfo {
  action: HotkeyAction;
  label: string;
}

export interface ActionGroup {
  title: string;
  actions: ActionInfo[];
}

export const sameAction = (a: HotkeyAction, b: HotkeyAction): boolean =>
  JSON.stringify(Object.entries(a).sort()) === JSON.stringify(Object.entries(b).sort());

/** Everything a hotkey can do with the current scenes and sources. */
export function hotkeyActions(collection: SceneCollection): ActionGroup[] {
  const groups: ActionGroup[] = [
    {
      title: "Recording",
      actions: [
        { action: { type: "toggle_recording" }, label: "Start or stop recording" },
        { action: { type: "toggle_pause" }, label: "Pause or resume recording" },
        { action: { type: "start_recording" }, label: "Start recording" },
        { action: { type: "stop_recording" }, label: "Stop recording" },
        { action: { type: "screenshot" }, label: "Take a screenshot" },
      ],
    },
    {
      title: "Replay",
      actions: [
        { action: { type: "save_replay" }, label: "Save the replay" },
        { action: { type: "toggle_replay" }, label: "Switch the replay on or off" },
      ],
    },
    {
      title: "Streaming",
      actions: [
        { action: { type: "toggle_streaming" }, label: "Go live or end the stream" },
        { action: { type: "start_streaming" }, label: "Go live" },
        { action: { type: "stop_streaming" }, label: "End the stream" },
      ],
    },
    {
      title: "Scenes",
      actions: [
        { action: { type: "next_scene" }, label: "Next scene" },
        { action: { type: "previous_scene" }, label: "Previous scene" },
        ...collection.scenes.map((scene): ActionInfo => ({
          action: { type: "switch_scene", scene: scene.id },
          label: `Show ${scene.name}`,
        })),
      ],
    },
    {
      title: "Sound",
      actions: collection.sources.filter(hasAudio).flatMap((source): ActionInfo[] => [
        {
          action: { type: "toggle_mute", source: source.id },
          label: `Mute or unmute ${source.name}`,
        },
        { action: { type: "mute", source: source.id }, label: `Mute ${source.name}` },
        { action: { type: "unmute", source: source.id }, label: `Unmute ${source.name}` },
      ]),
    },
  ];
  return groups.filter((group) => group.actions.length > 0);
}
