import { ChevronDown, Layers, SlidersHorizontal } from "lucide-react";
import { useRef } from "react";
import type { NamedEntry } from "../bindings/NamedEntry";
import type { RecorderPhase } from "../bindings/RecorderPhase";
import type { ReplayPhase } from "../bindings/ReplayPhase";
import * as commands from "../bindings/commands";
import { type MenuEntry, MenuButton, closeMenu, openMenu, useMenu } from "../components/Menu";
import { duration, kbps } from "../lib/format";
import { itemMenu, transformMenu } from "../lib/menus";
import { type Plain, t } from "../lib/text";
import {
  addScene,
  duplicateItem,
  isBusy,
  isWorking,
  removeSelected,
  saveReplay,
  toggleRecording,
  toggleReplay,
  toggleStreaming,
  updateSettings,
} from "../state/actions";
import { app, useApp } from "../state/app";
import { attempt } from "../state/notices";
import { currentStatus, useStatus } from "../state/status";
import {
  DEFAULT_SIZES,
  confirm,
  openDialog,
  resizePanels,
  savePanelSizes,
  selected,
  useView,
} from "../state/view";
import { Logo } from "../components/Logo";

/** The program ends after asking about work in progress. */
function exit(): void {
  if (isWorking()) openDialog({ type: "close" });
  else void attempt(commands.quit());
}

interface TopMenu {
  label: Plain;
  entries: () => MenuEntry[];
}

const MENUS: TopMenu[] = [
  {
    label: "File",
    entries: () => [
      { label: t("Add source…"), run: () => openDialog({ type: "add_source" }) },
      { label: t("Add scene"), run: () => void addScene() },
      "line",
      { label: t("Import scenes…"), run: () => void importScenes() },
      { label: t("Export scenes…"), run: () => void attempt(commands.exportCollection()) },
      { label: t("Import profile…"), run: () => void importProfile() },
      { label: t("Export profile…"), run: () => void attempt(commands.exportProfile()) },
      "line",
      { label: t("Recordings…"), run: () => openDialog({ type: "recordings" }) },
      {
        label: t("Open recordings folder"),
        run: () => void attempt(commands.openRecordingsFolder()),
      },
      "line",
      {
        label: t("Settings…"),
        keys: "Ctrl+Comma",
        run: () => openDialog({ type: "settings", page: "general" }),
      },
      "line",
      { label: t("Exit"), run: exit },
    ],
  },
  {
    label: "Edit",
    entries: () => {
      const { can_undo, can_redo } = app().scenes;
      const target = selected();
      const item = target?.item;
      return [
        {
          label: t("Undo"),
          keys: "Ctrl+Z",
          disabled: !can_undo,
          run: () => void attempt(commands.undo()),
        },
        {
          label: t("Redo"),
          keys: "Ctrl+Y",
          disabled: !can_redo,
          run: () => void attempt(commands.redo()),
        },
        "line",
        {
          label: t("Rename source"),
          keys: "F2",
          disabled: !item,
          run: () => useView.setState({ renaming: item?.id ?? null }),
        },
        {
          label: t("Duplicate source"),
          keys: "Ctrl+D",
          disabled: !item,
          run: () => item && void duplicateItem(item, "copy"),
        },
        {
          label: t("Remove source"),
          keys: "Delete",
          disabled: !target,
          run: () => void removeSelected(),
        },
        "line",
        {
          label: t("Position and size"),
          disabled: !item,
          items: item ? transformMenu(item, target.source) : [],
        },
        {
          label: t("More for this source"),
          disabled: !item,
          items: item ? itemMenu(item, target.source) : [],
        },
      ];
    },
  },
  {
    label: "View",
    entries: () => {
      const { settings } = app();
      const theme = (value: typeof settings.theme, label: string) => ({
        label,
        checked: settings.theme === value,
        run: () => void updateSettings({ theme: value }),
      });
      return [
        {
          label: t("Preview"),
          checked: settings.preview_enabled,
          run: () => void updateSettings({ preview_enabled: !settings.preview_enabled }),
        },
        {
          label: t("Snap to edges"),
          checked: settings.snapping,
          run: () => void updateSettings({ snapping: !settings.snapping }),
        },
        "line",
        theme("dark", t("Dark")),
        theme("light", t("Light")),
        theme("system", t("Same as Windows")),
        "line",
        {
          label: t("Reset panel sizes"),
          run: () => {
            resizePanels(DEFAULT_SIZES);
            savePanelSizes();
          },
        },
      ];
    },
  },
  {
    label: "Tools",
    entries: () => {
      const status = currentStatus();
      const recording = status?.recorder.phase !== "idle";
      const streaming = status?.streamer.phase !== "idle";
      const replay = status?.replay.phase ?? "off";
      return [
        {
          label: recording ? t("Stop recording") : t("Start recording"),
          run: () => void toggleRecording(),
        },
        { label: streaming ? t("End stream") : t("Go live"), run: () => void toggleStreaming() },
        { label: t("Take a screenshot"), run: () => void attempt(commands.takeScreenshot()) },
        "line",
        {
          label: replay === "off" ? t("Switch replay on") : t("Switch replay off"),
          disabled: replay === "starting" || replay === "stopping",
          run: () => void toggleReplay(),
        },
        { label: t("Save replay"), disabled: replay !== "on", run: () => void saveReplay() },
        "line",
        { label: t("Hotkeys…"), run: () => openDialog({ type: "settings", page: "hotkeys" }) },
        { label: t("Encoders…"), run: () => openDialog({ type: "settings", page: "encoders" }) },
        { label: t("Plugins…"), run: () => openDialog({ type: "settings", page: "plugins" }) },
        "line",
        {
          label: t("Performance…"),
          run: () => openDialog({ type: "diagnostics", tab: "performance" }),
        },
        { label: t("Log…"), run: () => openDialog({ type: "diagnostics", tab: "log" }) },
        {
          label: t("Diagnostics report…"),
          run: () => openDialog({ type: "diagnostics", tab: "report" }),
        },
      ];
    },
  },
  {
    label: "Help",
    entries: () => [
      { label: t("Keyboard shortcuts"), keys: "F1", run: () => openDialog({ type: "shortcuts" }) },
      { label: t("Setup assistant…"), run: () => openDialog({ type: "welcome" }) },
      { label: t("About Recadra"), run: () => openDialog({ type: "about" }) },
    ],
  },
];

function MenuBar() {
  const bar = useRef<HTMLDivElement>(null);
  const owner = useMenu((s) => s.menu?.owner ?? null);
  const open = (index: number, focusFirst: boolean) => {
    const at = (index + MENUS.length) % MENUS.length;
    const menu = MENUS[at];
    const button = bar.current?.children[at];
    if (!menu || !(button instanceof HTMLElement)) return;
    button.focus();
    openMenu({
      label: t(menu.label),
      entries: menu.entries(),
      anchor: button.getBoundingClientRect(),
      align: "start",
      owner: button,
      step: (direction) => open(at + direction, true),
      focusFirst,
    });
  };
  const barIsOpen = owner !== null && owner.parentElement?.getAttribute("role") === "menubar";
  return (
    <div ref={bar} role="menubar" aria-label={t("Main menu")} className="menubar">
      {MENUS.map(({ label }, index) => (
        <button
          key={label}
          type="button"
          role="menuitem"
          aria-haspopup="menu"
          aria-expanded={barIsOpen && owner.textContent === t(label)}
          tabIndex={index === 0 ? 0 : -1}
          className="menubar-item"
          onClick={(e) => {
            if (barIsOpen && owner === e.currentTarget) closeMenu(true);
            else open(index, e.detail === 0);
          }}
          onPointerEnter={(e) => {
            if (barIsOpen && owner !== e.currentTarget) open(index, false);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              open(index, true);
            } else if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
              e.preventDefault();
              const next = index + (e.key === "ArrowRight" ? 1 : -1) + MENUS.length;
              const button = bar.current?.children[next % MENUS.length];
              if (button instanceof HTMLElement) button.focus();
            }
          }}
        >
          {t(label)}
        </button>
      ))}
    </div>
  );
}

async function importScenes(): Promise<void> {
  await attempt(
    commands.importCollection().then((entry) => entry && commands.openCollection(entry.id)),
  );
}

async function importProfile(): Promise<void> {
  await attempt(commands.importProfile().then((entry) => entry && commands.openProfile(entry.id)));
}

/** Asks for a name with a free one as a suggestion. */
async function askName(
  title: string,
  action: string,
  base: string,
  collection: boolean,
  submit: (name: string) => Promise<unknown>,
): Promise<void> {
  const value = await commands.suggestName(base, collection).catch(() => base);
  openDialog({ type: "name", title, action, value, submit });
}

function profileMenu(): MenuEntry[] {
  const { profiles, profile } = app();
  const current = profile.profile;
  const busy = isBusy();
  return [
    ...choices(profiles, current.id, busy, (id) => commands.openProfile(id)),
    "line",
    {
      label: t("New profile…"),
      disabled: busy,
      run: () =>
        void askName(t("New profile"), t("Create profile"), t("Profile"), false, commands.newProfile),
    },
    {
      label: t("Duplicate profile…"),
      disabled: busy,
      run: () =>
        void askName(
          t("Duplicate profile"),
          t("Create copy"),
          current.name,
          false,
          commands.duplicateProfile,
        ),
    },
    {
      label: t("Rename profile…"),
      run: () =>
        openDialog({
          type: "name",
          title: t("Rename profile"),
          action: t("Rename"),
          value: current.name,
          submit: (name) => commands.setProfile({ ...app().profile.profile, name }),
        }),
    },
    {
      label: t("Delete profile"),
      danger: true,
      disabled: busy || profiles.length < 2,
      run: () =>
        void confirm({
          title: t("Delete the profile \"{name}\"?", { name: current.name }),
          message:
            t("Its video, audio, recording and streaming settings and its stream key are deleted. Your recordings stay."),
          action: t("Delete profile"),
          danger: true,
        }).then((yes) => yes && attempt(commands.deleteProfile(current.id))),
    },
  ];
}

function collectionMenu(): MenuEntry[] {
  const { collections, scenes } = app();
  const current = scenes.collection;
  return [
    ...choices(collections, current.id, false, (id) => commands.openCollection(id)),
    "line",
    {
      label: t("New scene collection…"),
      run: () =>
        void askName(
          t("New scene collection"),
          t("Create collection"),
          t("Scenes"),
          true,
          commands.newCollection,
        ),
    },
    {
      label: t("Duplicate scene collection…"),
      run: () =>
        void askName(
          t("Duplicate scene collection"),
          t("Create copy"),
          current.name,
          true,
          commands.duplicateCollection,
        ),
    },
    {
      label: t("Rename scene collection…"),
      run: () =>
        openDialog({
          type: "name",
          title: t("Rename scene collection"),
          action: t("Rename"),
          value: current.name,
          submit: commands.renameCollection,
        }),
    },
    {
      label: t("Delete scene collection"),
      danger: true,
      disabled: collections.length < 2,
      run: () =>
        void confirm({
          title: t("Delete \"{name}\"?", { name: current.name }),
          message: t("All scenes and sources of this collection are deleted. This cannot be undone."),
          action: t("Delete collection"),
          danger: true,
        }).then((yes) => yes && attempt(commands.deleteCollection(current.id))),
    },
  ];
}

const choices = (
  entries: NamedEntry[],
  current: string,
  disabled: boolean,
  open: (id: string) => Promise<unknown>,
): MenuEntry[] =>
  entries.map((entry) => ({
    label: entry.name,
    checked: entry.id === current,
    disabled: disabled && entry.id !== current,
    run: () => void attempt(open(entry.id)),
  }));

const RECORDER_TEXT: Record<Exclude<RecorderPhase, "idle">, Plain> = {
  starting: "Starting",
  recording: "Recording",
  paused: "Paused",
  finishing: "Saving",
};

const REPLAY_TEXT: Record<Exclude<ReplayPhase, "off">, Plain> = {
  starting: "Starting replay",
  on: "Replay on",
  stopping: "Ending replay",
};

/** Shows at a glance whether something is being recorded, sent or kept. */
function Tally() {
  const recorder = useStatus((s) => s?.recorder);
  const streamer = useStatus((s) => s?.streamer);
  const replay = useStatus((s) => s?.replay);
  const recording = recorder?.recording;
  const stream = streamer?.stream;
  const servers = stream?.servers ?? [];
  const reached = servers.filter(({ network }) => network.phase === "live");
  return (
    <div className="tallies" role="status" aria-label={t("Recording, stream and replay")}>
      {recorder && recorder.phase !== "idle" && (
        <span className={recorder.phase === "recording" ? "tally" : "tally tally-hold"}>
          {t(RECORDER_TEXT[recorder.phase])}{" "}
          {recording && <time aria-hidden>{duration(recording.output.duration_ms)}</time>}
        </span>
      )}
      {streamer && streamer.phase !== "idle" && (
        <span className={streamer.phase === "live" ? "tally" : "tally tally-hold"}>
          {streamer.phase === "live"
            ? reached.length < servers.length
              ? t("Live on {reached} of {all}", { reached: reached.length, all: servers.length })
              : t("Live|state")
            : streamer.phase === "reconnecting"
              ? t("Reconnecting")
              : streamer.phase === "connecting"
                ? t("Connecting")
                : t("Ending")}{" "}
          {stream && <time aria-hidden>{duration(stream.output.duration_ms)}</time>}
          {stream && streamer.phase === "live" && (
            <span className="tally-rate" aria-hidden>
              {kbps(reached.reduce((sum, { network }) => sum + network.sent_kbps, 0))}
            </span>
          )}
        </span>
      )}
      {replay && replay.phase !== "off" && (
        <span className="tally tally-replay">
          {t(replay.saving ? "Saving replay" : REPLAY_TEXT[replay.phase])}
        </span>
      )}
    </div>
  );
}

export function TopBar() {
  const profile = useApp((a) => a.profile.profile.name);
  const collection = useApp((a) => a.scenes.collection.name);
  return (
    <header className="topbar">
      <Logo />
      <MenuBar />
      <Tally />
      <div className="switchers">
        <MenuButton
          kind="quiet"
          icon={Layers}
          menuLabel={t("Scene collection")}
          align="end"
          entries={collectionMenu}
          tip={t("Scene collection")}
          aria-label={t("Scene collection: {collection}", { collection })}
        >
          <span className="clip">{collection}</span>
          <ChevronDown size={13} aria-hidden />
        </MenuButton>
        <MenuButton
          kind="quiet"
          icon={SlidersHorizontal}
          menuLabel={t("Profile")}
          align="end"
          entries={profileMenu}
          tip={t("Profile with video, audio, recording and streaming settings")}
          aria-label={t("Profile: {profile}", { profile })}
        >
          <span className="clip">{profile}</span>
          <ChevronDown size={13} aria-hidden />
        </MenuButton>
      </div>
    </header>
  );
}
