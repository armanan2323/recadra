import { ChevronDown, Layers, SlidersHorizontal } from "lucide-react";
import { useRef } from "react";
import type { NamedEntry } from "../bindings/NamedEntry";
import type { RecorderPhase } from "../bindings/RecorderPhase";
import type { ReplayPhase } from "../bindings/ReplayPhase";
import * as commands from "../bindings/commands";
import { type MenuEntry, MenuButton, closeMenu, openMenu, useMenu } from "../components/Menu";
import { duration, kbps } from "../lib/format";
import { itemMenu, transformMenu } from "../lib/menus";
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
  label: string;
  entries: () => MenuEntry[];
}

const MENUS: TopMenu[] = [
  {
    label: "File",
    entries: () => [
      { label: "Add source…", run: () => openDialog({ type: "add_source" }) },
      { label: "Add scene", run: () => void addScene() },
      "line",
      { label: "Import scenes…", run: () => void importScenes() },
      { label: "Export scenes…", run: () => void attempt(commands.exportCollection()) },
      { label: "Import profile…", run: () => void importProfile() },
      { label: "Export profile…", run: () => void attempt(commands.exportProfile()) },
      "line",
      { label: "Recordings…", run: () => openDialog({ type: "recordings" }) },
      {
        label: "Open recordings folder",
        run: () => void attempt(commands.openRecordingsFolder()),
      },
      "line",
      {
        label: "Settings…",
        keys: "Ctrl+Comma",
        run: () => openDialog({ type: "settings", page: "general" }),
      },
      "line",
      { label: "Exit", run: exit },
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
          label: "Undo",
          keys: "Ctrl+Z",
          disabled: !can_undo,
          run: () => void attempt(commands.undo()),
        },
        {
          label: "Redo",
          keys: "Ctrl+Y",
          disabled: !can_redo,
          run: () => void attempt(commands.redo()),
        },
        "line",
        {
          label: "Rename source",
          keys: "F2",
          disabled: !item,
          run: () => useView.setState({ renaming: item?.id ?? null }),
        },
        {
          label: "Duplicate source",
          keys: "Ctrl+D",
          disabled: !item,
          run: () => item && void duplicateItem(item, "copy"),
        },
        {
          label: "Remove source",
          keys: "Delete",
          disabled: !target,
          run: () => void removeSelected(),
        },
        "line",
        {
          label: "Position and size",
          disabled: !item,
          items: item ? transformMenu(item, target.source) : [],
        },
        {
          label: "More for this source",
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
          label: "Preview",
          checked: settings.preview_enabled,
          run: () => void updateSettings({ preview_enabled: !settings.preview_enabled }),
        },
        {
          label: "Snap to edges",
          checked: settings.snapping,
          run: () => void updateSettings({ snapping: !settings.snapping }),
        },
        "line",
        theme("dark", "Dark"),
        theme("light", "Light"),
        theme("system", "Same as Windows"),
        "line",
        {
          label: "Reset panel sizes",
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
          label: recording ? "Stop recording" : "Start recording",
          run: () => void toggleRecording(),
        },
        { label: streaming ? "End stream" : "Go live", run: () => void toggleStreaming() },
        { label: "Take a screenshot", run: () => void attempt(commands.takeScreenshot()) },
        "line",
        {
          label: replay === "off" ? "Switch replay on" : "Switch replay off",
          disabled: replay === "starting" || replay === "stopping",
          run: () => void toggleReplay(),
        },
        { label: "Save replay", disabled: replay !== "on", run: () => void saveReplay() },
        "line",
        { label: "Hotkeys…", run: () => openDialog({ type: "settings", page: "hotkeys" }) },
        { label: "Encoders…", run: () => openDialog({ type: "settings", page: "encoders" }) },
        { label: "Plugins…", run: () => openDialog({ type: "settings", page: "plugins" }) },
        "line",
        {
          label: "Performance…",
          run: () => openDialog({ type: "diagnostics", tab: "performance" }),
        },
        { label: "Log…", run: () => openDialog({ type: "diagnostics", tab: "log" }) },
        {
          label: "Diagnostics report…",
          run: () => openDialog({ type: "diagnostics", tab: "report" }),
        },
      ];
    },
  },
  {
    label: "Help",
    entries: () => [
      { label: "Keyboard shortcuts", keys: "F1", run: () => openDialog({ type: "shortcuts" }) },
      { label: "Setup assistant…", run: () => openDialog({ type: "welcome" }) },
      { label: "About Recadra", run: () => openDialog({ type: "about" }) },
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
      label: menu.label,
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
    <div ref={bar} role="menubar" aria-label="Main menu" className="menubar">
      {MENUS.map(({ label }, index) => (
        <button
          key={label}
          type="button"
          role="menuitem"
          aria-haspopup="menu"
          aria-expanded={barIsOpen && owner.textContent === label}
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
          {label}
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
      label: "New profile…",
      disabled: busy,
      run: () =>
        void askName("New profile", "Create profile", "Profile", false, commands.newProfile),
    },
    {
      label: "Duplicate profile…",
      disabled: busy,
      run: () =>
        void askName(
          "Duplicate profile",
          "Create copy",
          current.name,
          false,
          commands.duplicateProfile,
        ),
    },
    {
      label: "Rename profile…",
      run: () =>
        openDialog({
          type: "name",
          title: "Rename profile",
          action: "Rename",
          value: current.name,
          submit: (name) => commands.setProfile({ ...app().profile.profile, name }),
        }),
    },
    {
      label: "Delete profile",
      danger: true,
      disabled: busy || profiles.length < 2,
      run: () =>
        void confirm({
          title: `Delete the profile "${current.name}"?`,
          message:
            "Its video, audio, recording and streaming settings and its stream key are deleted. Your recordings stay.",
          action: "Delete profile",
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
      label: "New scene collection…",
      run: () =>
        void askName(
          "New scene collection",
          "Create collection",
          "Scenes",
          true,
          commands.newCollection,
        ),
    },
    {
      label: "Duplicate scene collection…",
      run: () =>
        void askName(
          "Duplicate scene collection",
          "Create copy",
          current.name,
          true,
          commands.duplicateCollection,
        ),
    },
    {
      label: "Rename scene collection…",
      run: () =>
        openDialog({
          type: "name",
          title: "Rename scene collection",
          action: "Rename",
          value: current.name,
          submit: commands.renameCollection,
        }),
    },
    {
      label: "Delete scene collection",
      danger: true,
      disabled: collections.length < 2,
      run: () =>
        void confirm({
          title: `Delete "${current.name}"?`,
          message: "All scenes and sources of this collection are deleted. This cannot be undone.",
          action: "Delete collection",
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

const RECORDER_TEXT: Record<RecorderPhase, string> = {
  idle: "",
  starting: "Starting",
  recording: "Recording",
  paused: "Paused",
  finishing: "Saving",
};

const REPLAY_TEXT: Record<ReplayPhase, string> = {
  off: "",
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
    <div className="tallies" role="status" aria-label="Recording, stream and replay">
      {recorder && recorder.phase !== "idle" && (
        <span className={recorder.phase === "recording" ? "tally" : "tally tally-hold"}>
          {RECORDER_TEXT[recorder.phase]}{" "}
          {recording && <time aria-hidden>{duration(recording.output.duration_ms)}</time>}
        </span>
      )}
      {streamer && streamer.phase !== "idle" && (
        <span className={streamer.phase === "live" ? "tally" : "tally tally-hold"}>
          {streamer.phase === "live"
            ? reached.length < servers.length
              ? `Live on ${reached.length} of ${servers.length}`
              : "Live"
            : streamer.phase === "reconnecting"
              ? "Reconnecting"
              : streamer.phase === "connecting"
                ? "Connecting"
                : "Ending"}{" "}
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
          {replay.saving ? "Saving replay" : REPLAY_TEXT[replay.phase]}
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
          menuLabel="Scene collection"
          align="end"
          entries={collectionMenu}
          tip="Scene collection"
          aria-label={`Scene collection: ${collection}`}
        >
          <span className="clip">{collection}</span>
          <ChevronDown size={13} aria-hidden />
        </MenuButton>
        <MenuButton
          kind="quiet"
          icon={SlidersHorizontal}
          menuLabel="Profile"
          align="end"
          entries={profileMenu}
          tip="Profile with video, audio, recording and streaming settings"
          aria-label={`Profile: ${profile}`}
        >
          <span className="clip">{profile}</span>
          <ChevronDown size={13} aria-hidden />
        </MenuButton>
      </div>
    </header>
  );
}
