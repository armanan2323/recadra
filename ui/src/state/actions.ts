/** What the user can do from several places, such as buttons, menus and keys. */
import type { Edit } from "../bindings/Edit";
import type { Edited } from "../bindings/Edited";
import type { NoticeAction } from "../bindings/NoticeAction";
import type { Scene } from "../bindings/Scene";
import type { SceneItem } from "../bindings/SceneItem";
import type { Source } from "../bindings/Source";
import * as commands from "../bindings/commands";
import { count } from "../lib/format";
import { destinations } from "../lib/streaming";
import { t } from "../lib/text";
import { app } from "./app";
import { attempt, showError, showNotice } from "./notices";
import { currentStatus, refreshStatus } from "./status";
import { confirm, openDialog, select, selected, useView } from "./view";

/** Changes scenes or sources. Problems are shown to the user. */
export async function edit(change: Edit): Promise<Edited | null> {
  try {
    return await commands.edit(change);
  } catch (error) {
    showError(error);
    return null;
  }
}

export const currentScene = (): Scene | undefined => {
  const { collection } = app().scenes;
  return collection.scenes.find((s) => s.id === collection.current_scene);
};

// Recording and streaming

export async function toggleRecording(): Promise<void> {
  const phase = currentStatus()?.recorder.phase ?? "idle";
  if (phase === "idle") {
    await attempt(commands.startRecording());
  } else if (phase === "recording" || phase === "paused") {
    const sure =
      !app().settings.confirm_stop_recording ||
      (await confirm({
        title: t("Stop recording?"),
        message: t("The file is completed and added to your recordings."),
        action: t("Stop recording"),
      }));
    if (sure) await attempt(commands.stopRecording());
  }
  await refreshStatus();
}

export async function togglePause(): Promise<void> {
  const phase = currentStatus()?.recorder.phase;
  if (phase === "recording" || phase === "paused") {
    await attempt(commands.pauseRecording(phase === "recording"));
    await refreshStatus();
  }
}

export async function toggleStreaming(): Promise<void> {
  const phase = currentStatus()?.streamer.phase ?? "idle";
  if (phase === "stopping") return;
  const { settings, profile } = app();
  if (phase === "idle") {
    const servers = destinations(profile);
    const [first, second] = servers;
    const incomplete = servers.find((server) => !server.ready);
    if (incomplete) {
      showNotice({
        level: "info",
        message:
          incomplete.id === "first"
            ? t("Enter the server and the stream key first.")
            : t("Enter the address and the stream key of the second server, or switch it off."),
        detail: null,
        action: null,
      });
      openDialog({ type: "settings", page: "streaming" });
      return;
    }
    const sure =
      !settings.confirm_streaming ||
      (await confirm({
        title: t("Go live?"),
        message:
          first && second
            ? t("Your picture and sound will be sent to {first} and {second}.", {
                first: first.address,
                second: second.address,
              })
            : t("Your picture and sound will be sent to {address}.", { address: first?.address ?? "" }),
        action: t("Go live"),
      }));
    if (!sure) return;
    // Connecting takes a while. The status shows its progress.
    const started = attempt(commands.startStreaming());
    setTimeout(() => void refreshStatus(), 50);
    await started;
  } else {
    const sure =
      phase === "connecting" ||
      !settings.confirm_streaming ||
      (await confirm({
        title: t("End the stream?"),
        message: t("Viewers will be disconnected."),
        action: t("End stream"),
        danger: true,
      }));
    if (sure) await attempt(commands.stopStreaming());
  }
  await refreshStatus();
}

/** Switches the replay on or off. What was not saved is forgotten without a question. */
export async function toggleReplay(): Promise<void> {
  const phase = currentStatus()?.replay.phase ?? "off";
  if (phase === "off") {
    // Opening an encoder can take a moment. The status shows it.
    const started = attempt(commands.startReplay());
    setTimeout(() => void refreshStatus(), 50);
    await started;
  } else if (phase === "on") {
    await attempt(commands.stopReplay());
  }
  await refreshStatus();
}

export async function saveReplay(): Promise<void> {
  await attempt(commands.saveReplay());
  await refreshStatus();
}

/** Whether something is running that must not end by accident. */
export const isWorking = (): boolean => {
  const status = currentStatus();
  if (!status) return false;
  const { recorder, streamer, jobs } = status;
  return recorder.phase !== "idle" || streamer.phase !== "idle" || jobs.length > 0;
};

/** Whether something needs the picture and sound as they are, so that their format is fixed. */
export const isBusy = (): boolean => {
  const status = currentStatus();
  if (!status) return false;
  const { recorder, streamer, replay } = status;
  return recorder.phase !== "idle" || streamer.phase !== "idle" || replay.phase !== "off";
};

// Scenes

export async function addScene(): Promise<void> {
  const added = await edit({ type: "add_scene", name: t("Scene") });
  if (!added?.scene) return;
  await attempt(commands.switchScene(added.scene));
  // The number that it got is rarely the name that it should have.
  useView.setState({ renaming: added.scene });
}

export async function removeScene(scene: Scene): Promise<void> {
  const sure = await confirm({
    title: t("Delete \"{name}\"?", { name: scene.name }),
    message:
      scene.items.length > 0
        ? t("The scene and its {sources} will be removed. You can undo this until you close Recadra.", {
            sources: count(scene.items.length, "source"),
          })
        : t("The scene will be removed. You can undo this until you close Recadra."),
    action: t("Delete scene"),
    danger: true,
  });
  if (sure) await edit({ type: "remove_scene", scene: scene.id });
}

// Sources

export async function removeItem(item: SceneItem, source: Source): Promise<void> {
  const { collection } = app().scenes;
  const uses = collection.scenes.flatMap((s) => s.items).filter((i) => i.source_id === source.id);
  const sure = await confirm({
    title: t("Remove \"{name}\"?", { name: source.name }),
    message:
      uses.length > 1
        ? t("The source is removed from this scene. It stays in the other scenes that use it. You can undo this until you close Recadra.")
        : t("The source is removed from this scene. You can undo this until you close Recadra."),
    action: t("Remove source"),
    danger: true,
  });
  if (!sure) return;
  await edit({ type: "remove_item", scene: collection.current_scene, item: item.id });
  if (selected()?.item?.id === item.id || !selected()) select(null);
}

export async function removeGlobalAudio(source: Source): Promise<void> {
  const sure = await confirm({
    title: t("Remove \"{name}\"?", { name: source.name }),
    message: t("The sound is removed from all scenes. You can undo this until you close Recadra."),
    action: t("Remove source"),
    danger: true,
  });
  if (!sure) return;
  await edit({ type: "remove_global_audio", source: source.id });
  select(null);
}

/** Removes what is selected. */
export async function removeSelected(): Promise<void> {
  const target = selected();
  if (!target) return;
  if (target.item) await removeItem(target.item, target.source);
  else await removeGlobalAudio(target.source);
}

export async function duplicateItem(item: SceneItem, mode: "reference" | "copy"): Promise<void> {
  const scene = app().scenes.collection.current_scene;
  const added = await edit({ type: "duplicate_item", scene, item: item.id, mode });
  if (added?.item && added.source) select({ source: added.source, item: added.item });
}

export async function updateSettings(
  change: Partial<ReturnType<typeof app>["settings"]>,
): Promise<boolean> {
  return attempt(commands.setSettings({ ...app().settings, ...change }));
}

// Notices

export const noticeActionLabel = (action: NoticeAction): string => {
  switch (action.type) {
    case "reveal_recording":
    case "reveal_file":
      return t("Show in folder");
    case "repair_recording":
      return t("Repair");
  }
};

export async function runNoticeAction(action: NoticeAction): Promise<void> {
  switch (action.type) {
    case "reveal_recording":
      await attempt(commands.revealRecording(action.recording));
      break;
    case "repair_recording":
      await attempt(commands.repairRecording(action.recording));
      break;
    case "reveal_file":
      await attempt(commands.revealFile(action.file));
      break;
  }
}
