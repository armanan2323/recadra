import { useState } from "react";
import * as commands from "../bindings/commands";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { LanguageSelect } from "../components/LanguageSelect";
import { Field, Select, Toggle } from "../components/fields";
import { PathPicker, displayLabel } from "../inspector/pickers";
import { defaultKind } from "../lib/sources";
import { said, t } from "../lib/text";
import { updateSettings } from "../state/actions";
import { app, useApp } from "../state/app";
import { useLoaded } from "../state/loaded";
import { errorText } from "../state/notices";
import { select } from "../state/view";

const inputs = () => commands.audioDevices("input");

/** Sets up the first scene. Nothing is captured before the user has chosen it here. */
export function WelcomeDialog({ onClose }: { onClose: () => void }) {
  /** As it was opened. The setting changes a moment before the window closes. */
  const [first] = useState(() => !app().settings.setup_finished);
  const language = useApp((a) => a.settings.language);
  const displays = useLoaded(commands.displays);
  const microphones = useLoaded(inputs);
  const primary = displays.value?.find((d) => d.primary) ?? displays.value?.[0];
  /** `null` until the user has chosen something else than the suggestion. */
  const [display, setDisplay] = useState<string | null>(null);
  const [desktopAudio, setDesktopAudio] = useState(true);
  const [microphone, setMicrophone] = useState("");
  const [folder, setFolder] = useState(() => app().profile.profile.recording.directory);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const chosenDisplay = display ?? primary?.id ?? "";

  const done = async () => {
    await commands.setSettings({ ...app().settings, setup_finished: true });
    onClose();
  };
  const setUp = async () => {
    setBusy(true);
    setError(null);
    try {
      const scene = app().scenes.collection.current_scene;
      const screen = displays.value?.find((d) => d.id === chosenDisplay);
      if (screen) {
        const { profile } = app().profile;
        const size = { width: screen.width & ~1, height: screen.height & ~1 };
        // Without other sources, the canvas can take the size of the display.
        const empty = app().scenes.collection.scenes.every((s) => s.items.length === 0);
        if (empty && size.width <= 8192 && size.height <= 8192) {
          const output = size.height > 1440 ? { width: 1920, height: Math.round((1920 * size.height) / size.width / 2) * 2 } : size;
          await commands.setProfile({ ...profile, video: { ...profile.video, base: size, output } });
        }
        const kind = defaultKind("display");
        if (kind.type === "display") {
          kind.settings.display_id = screen.id;
          kind.settings.display_name = screen.name;
        }
        await commands.edit({ type: "add_source", scene, name: t("Display"), kind });
      }
      if (desktopAudio) {
        await commands.edit({
          type: "add_global_audio",
          name: t("Desktop audio|name"),
          kind: defaultKind("audio_output"),
        });
      }
      const input = microphones.value?.find((d) => d.id === microphone);
      if (input) {
        await commands.edit({
          type: "add_global_audio",
          name: t("Microphone"),
          kind: { type: "audio_input", settings: { device_id: input.id, device_name: input.name } },
        });
      }
      const { profile } = app().profile;
      if (folder !== profile.recording.directory) {
        await commands.setProfile({
          ...profile,
          recording: { ...profile.recording, directory: folder },
        });
      }
      select(null);
      await done();
    } catch (problem) {
      setError(errorText(problem));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={first ? t("Welcome to Recadra") : t("Setup assistant")}
      className="dialog-welcome"
      onClose={() => void done().catch(onClose)}
      footer={
        <>
          <p className="dialog-status field-error" role={error ? "alert" : undefined}>
            {error}
          </p>
          <Button disabled={busy} onClick={() => void done().catch(onClose)}>
            {first ? t("Start with an empty scene") : t("Cancel")}
          </Button>
          <Button kind="primary" disabled={busy || displays.loading} onClick={() => void setUp()}>
            {first ? t("Set up") : t("Add to this scene")}
          </Button>
        </>
      }
    >
      <div className="form">
        <Field label={t("Language (Язык)")}>
          <LanguageSelect
            value={language}
            onChange={(chosen) => void updateSettings({ language: chosen })}
          />
        </Field>
      </div>
      <p>
        {t("Choose what your first scene contains. You can change all of it later. Nothing is recorded before you press Record, and nothing is sent before you go live.")}
      </p>
      <div className="form">
        <Field label={t("Display")} error={displays.error}>
          <Select
            value={chosenDisplay}
            options={[
              ...(displays.value ?? []).map((d) => ({
                value: d.id,
                label: displayLabel(d),
              })),
              { value: "", label: t("Do not capture a display") },
            ]}
            onChange={setDisplay}
          />
        </Field>
        <Toggle
          label={t("Capture desktop audio")}
          hint={t("Everything that you hear through the default playback device.")}
          checked={desktopAudio}
          onChange={setDesktopAudio}
        />
        <Field
          label={t("Microphone")}
          error={microphones.error}
          hint={microphone ? t("It is switched on as soon as you finish the setup.") : undefined}
        >
          <Select
            value={microphone}
            options={[
              { value: "", label: t("No microphone") },
              ...(microphones.value ?? []).map((d) => ({ value: d.id, label: said(d.name) })),
            ]}
            onChange={setMicrophone}
          />
        </Field>
        <PathPicker
          label={t("Recordings folder")}
          choice="folder"
          value={folder}
          empty={t("Videos folder of Windows")}
          onChange={setFolder}
        />
      </div>
    </Dialog>
  );
}
