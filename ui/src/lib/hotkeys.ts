import type { HotkeyAction } from "../bindings/HotkeyAction";
import type { SceneCollection } from "../bindings/SceneCollection";
import { hasAudio } from "./sources";
import { t } from "./text";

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
      title: t("Recording"),
      actions: [
        { action: { type: "toggle_recording" }, label: t("Start or stop recording") },
        { action: { type: "toggle_pause" }, label: t("Pause or resume recording") },
        { action: { type: "start_recording" }, label: t("Start recording") },
        { action: { type: "stop_recording" }, label: t("Stop recording") },
        { action: { type: "screenshot" }, label: t("Take a screenshot") },
      ],
    },
    {
      title: t("Replay"),
      actions: [
        { action: { type: "save_replay" }, label: t("Save the replay") },
        { action: { type: "toggle_replay" }, label: t("Switch the replay on or off") },
      ],
    },
    {
      title: t("Streaming"),
      actions: [
        { action: { type: "toggle_streaming" }, label: t("Go live or end the stream") },
        { action: { type: "start_streaming" }, label: t("Go live") },
        { action: { type: "stop_streaming" }, label: t("End the stream") },
      ],
    },
    {
      title: t("Scenes"),
      actions: [
        { action: { type: "next_scene" }, label: t("Next scene") },
        { action: { type: "previous_scene" }, label: t("Previous scene") },
        ...collection.scenes.map((scene): ActionInfo => ({
          action: { type: "switch_scene", scene: scene.id },
          label: t("Show {name}", { name: scene.name }),
        })),
      ],
    },
    {
      title: t("Sound"),
      actions: collection.sources.filter(hasAudio).flatMap((source): ActionInfo[] => [
        {
          action: { type: "toggle_mute", source: source.id },
          label: t("Mute or unmute {name}", { name: source.name }),
        },
        { action: { type: "mute", source: source.id }, label: t("Mute {name}", { name: source.name }) },
        { action: { type: "unmute", source: source.id }, label: t("Unmute {name}", { name: source.name }) },
      ]),
    },
  ];
  return groups.filter((group) => group.actions.length > 0);
}
