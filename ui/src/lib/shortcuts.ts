import { useEffect } from "react";
import * as commands from "../bindings/commands";
import { duplicateItem, removeSelected } from "../state/actions";
import { app } from "../state/app";
import { attempt } from "../state/notices";
import { openDialog, selected, useView } from "../state/view";
import { comboOf, isTyping } from "./keys";
import type { Plain } from "./text";

/** Shortcuts with a fixed meaning. `crates/recadra-hotkeys/src/rules.rs` keeps hotkeys off them. */
const FIXED: Partial<Record<string, () => void>> = {
  "Ctrl+Z": () => void attempt(commands.undo()),
  "Ctrl+Y": () => void attempt(commands.redo()),
  "Ctrl+Shift+Z": () => void attempt(commands.redo()),
  "Ctrl+Comma": () => openDialog({ type: "settings", page: "general" }),
  "Ctrl+D": () => {
    const item = selected()?.item;
    if (item) void duplicateItem(item, "copy");
  },
  F1: () => openDialog({ type: "shortcuts" }),
  F2: () => {
    const item = selected()?.item;
    if (item) useView.setState({ renaming: item.id });
  },
  F10: () => document.querySelector<HTMLElement>("[role=menubar] > button")?.focus(),
  Delete: () => void removeSelected(),
};

export interface Shortcut {
  /** A combination, or how the pointer is used. */
  keys: string | { how: Plain };
  text: Plain;
}

/** What the help window lists. */
export const SHORTCUTS: { title: Plain; rows: Shortcut[] }[] = [
  {
    title: "Everywhere",
    rows: [
      { keys: "Ctrl+Z", text: "Undo" },
      { keys: "Ctrl+Y", text: "Redo" },
      { keys: "Ctrl+Comma", text: "Open settings" },
      { keys: "F1", text: "Show this list" },
      { keys: "F10", text: "Go to the menu" },
    ],
  },
  {
    title: "Scenes and sources",
    rows: [
      { keys: "F2", text: "Rename" },
      { keys: "Ctrl+D", text: "Duplicate the source" },
      { keys: "Delete", text: "Remove" },
      { keys: "Alt+Up", text: "Move up in the list" },
      { keys: "Alt+Down", text: "Move down in the list" },
      { keys: "Shift+F10", text: "Open the menu of an entry" },
    ],
  },
  {
    title: "Preview",
    rows: [
      { keys: { how: "Arrow keys" }, text: "Move the source by 1 pixel, with Shift by 10" },
      { keys: { how: "Drag with Shift" }, text: "Move in one direction, or resize without fixed proportions" },
      { keys: { how: "Drag with Ctrl" }, text: "Ignore edges that attract the source" },
      { keys: { how: "Pull a handle with Alt" }, text: "Crop" },
      { keys: { how: "Click with Alt" }, text: "Select the source below" },
      { keys: "Escape", text: "Undo the current movement, or select nothing" },
    ],
  },
];

/** Handles shortcuts and the hotkeys that only work inside Recadra. */
export function useShortcuts(): void {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const combo = comboOf(event);
      if (!combo || event.defaultPrevented) return;
      const typing = isTyping(event.target);
      const inDialog = useView.getState().dialogs.length > 0;
      const plain = !event.ctrlKey && !event.altKey && !/^F\d+$/.test(combo);
      const fixed = FIXED[combo];
      if (fixed) {
        // Text fields have their own undo.
        if (typing || inDialog) return;
        event.preventDefault();
        fixed();
        return;
      }
      if (typing && plain) return;
      const binding = app().settings.hotkeys.find(
        (b) => b.scope === "application" && b.keys.toLowerCase() === combo.toLowerCase(),
      );
      if (binding && !event.repeat) {
        event.preventDefault();
        void attempt(commands.perform(binding.action));
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
}
