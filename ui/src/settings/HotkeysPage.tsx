import { Plus, X } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useState } from "react";
import type { HotkeyBinding } from "../bindings/HotkeyBinding";
import type { HotkeyProblem } from "../bindings/HotkeyProblem";
import * as commands from "../bindings/commands";
import { Button, IconButton } from "../components/Button";
import { Select } from "../components/fields";
import { cx } from "../lib/cx";
import { type ActionInfo, hotkeyActions, sameAction } from "../lib/hotkeys";
import { comboOf, shownCombo } from "../lib/keys";
import { said, t } from "../lib/text";
import { useApp } from "../state/app";
import { useLoaded } from "../state/loaded";
import { useSettingsDraft } from "./draft";
import { Found, Group } from "./parts";

/** Waits for a key combination. Hotkeys do nothing in the meantime. */
function KeyCapture({ onDone }: { onDone: (keys: string | null) => void }) {
  const [held, setHeld] = useState("");
  useEffect(() => {
    void commands.suspendHotkeys(true).catch(() => undefined);
    const down = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopImmediatePropagation();
      const combo = comboOf(event);
      if (combo === "Escape") onDone(null);
      else if (combo) onDone(combo);
      else
        setHeld(
          [event.ctrlKey && "Ctrl", event.altKey && "Alt", event.shiftKey && "Shift"]
            .filter(Boolean)
            .join("+"),
        );
    };
    const up = () => setHeld("");
    const leave = () => onDone(null);
    window.addEventListener("keydown", down, true);
    window.addEventListener("keyup", up, true);
    window.addEventListener("blur", leave);
    window.addEventListener("pointerdown", leave, true);
    return () => {
      window.removeEventListener("keydown", down, true);
      window.removeEventListener("keyup", up, true);
      window.removeEventListener("blur", leave);
      window.removeEventListener("pointerdown", leave, true);
      void commands.suspendHotkeys(false).catch(() => undefined);
    };
  }, [onDone]);
  return (
    <span className="capture" role="status">
      {held ? `${held}+…` : t("Press the keys, or Esc to cancel")}
    </span>
  );
}

export function HotkeysPage() {
  const { settings, setSettings } = useSettingsDraft();
  const saved = useApp((a) => a.settings.hotkeys);
  const registered = useApp((a) => a.hotkeys);
  const collection = useApp((a) => a.scenes.collection);
  const { hotkeys } = settings;
  /** The binding whose keys are being pressed, or an action that gets a new one. */
  const [capturing, setCapturing] = useState<{ index: number | null; info: ActionInfo } | null>(null);
  const check = useCallback(() => commands.checkHotkeys(hotkeys), [hotkeys]);
  const checked = useLoaded<HotkeyProblem[]>(check);
  // Windows can only refuse a combination after it was saved.
  const problems = JSON.stringify(hotkeys) === JSON.stringify(saved) ? registered : checked.value;
  const groups = hotkeyActions(collection);
  const known = groups.flatMap((g) => g.actions);
  const foreign = hotkeys
    .map((binding, index) => ({ binding, index }))
    .filter(({ binding }) => !known.some((k) => sameAction(k.action, binding.action)));

  const set = (next: HotkeyBinding[]) => setSettings({ hotkeys: next });
  const finish = useCallback(
    (keys: string | null) => {
      setCapturing(null);
      if (!capturing || keys === null) return;
      const { index, info } = capturing;
      setSettings({
        hotkeys:
          index === null
            ? [...hotkeys, { action: info.action, keys, scope: "global" }]
            : hotkeys.map((b, n) => (n === index ? { ...b, keys } : b)),
      });
    },
    [capturing, hotkeys, setSettings],
  );

  /** `more` is a button behind the last combination of an action. */
  const bindingRow = (
    binding: HotkeyBinding,
    index: number,
    info: ActionInfo,
    more?: ReactNode,
  ) => {
    const problem = problems?.find((p) => p.index === index)?.message;
    return (
      <div key={index} className="binding">
        {capturing?.index === index ? (
          <KeyCapture onDone={finish} />
        ) : (
          <button
            type="button"
            className={cx("keys", !!problem && "keys-wrong")}
            data-tip={t("Change the keys")}
            aria-label={t("{label}: {keys}. Change the keys", { label: info.label, keys: shownCombo(binding.keys) })}
            onClick={() => setCapturing({ index, info })}
          >
            {shownCombo(binding.keys)}
          </button>
        )}
        <Select
          label={t("Where {keys} works", { keys: shownCombo(binding.keys) })}
          value={binding.scope}
          options={[
            { value: "global", label: t("In all programs") },
            { value: "application", label: t("Only in Recadra") },
          ]}
          onChange={(scope) => set(hotkeys.map((b, n) => (n === index ? { ...b, scope } : b)))}
        />
        <IconButton
          icon={X}
          label={t("Remove {keys}", { keys: shownCombo(binding.keys) })}
          size={14}
          onClick={() => set(hotkeys.filter((_, n) => n !== index))}
        />
        <span className="binding-more">{more}</span>
        {problem && (
          <p className="field-note field-error" role="alert">
            {said(problem)}
          </p>
        )}
      </div>
    );
  };

  return (
    <>
      {groups.map((group) => (
        <Group key={group.title} title={group.title}>
          {group.actions.map((info) => {
            const own = hotkeys
              .map((binding, index) => ({ binding, index }))
              .filter(({ binding }) => sameAction(binding.action, info.action));
            const adding =
              capturing?.index === null && sameAction(capturing.info.action, info.action);
            const more = !adding && (
              <IconButton
                icon={Plus}
                size={14}
                label={t("Add other keys for: {label}", { label: info.label })}
                onClick={() => setCapturing({ index: null, info })}
              />
            );
            return (
              <Found
                key={JSON.stringify(info.action)}
                words={`${info.label} hotkey shortcut keys ${own.map((o) => o.binding.keys).join(" ")}`}
              >
                <div className="hotkey">
                  <span className="hotkey-label">{info.label}</span>
                  <div className="hotkey-keys">
                    {own.map(({ binding, index }, n) =>
                      bindingRow(binding, index, info, n === own.length - 1 && more),
                    )}
                    {adding && <KeyCapture onDone={finish} />}
                    {!adding && own.length === 0 && (
                      <Button
                        kind="quiet"
                        aria-label={t("Set keys for: {label}", { label: info.label })}
                        onClick={() => setCapturing({ index: null, info })}
                      >
                        {t("Set keys")}
                      </Button>
                    )}
                  </div>
                </div>
              </Found>
            );
          })}
        </Group>
      ))}
      {foreign.length > 0 && (
        <Group title={t("Other scene collections")}>
          {foreign.map(({ binding, index }) => (
            <Found key={index} words={`hotkey ${binding.keys}`}>
              <div className="hotkey">
                <span className="hotkey-label">
                  {"scene" in binding.action
                    ? t("Shows a scene of another collection")
                    : t("Changes the sound of a source of another collection")}
                </span>
                <div className="hotkey-keys">
                  {bindingRow(binding, index, { action: binding.action, label: t("Hotkey") })}
                </div>
              </div>
            </Found>
          ))}
        </Group>
      )}
    </>
  );
}
