import {
  AudioLines,
  Cpu,
  Film,
  Keyboard,
  type LucideIcon,
  Monitor,
  Puzzle,
  Radio,
  Search,
  Settings2,
  Wrench,
} from "lucide-react";
import { type ComponentType, useState } from "react";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { cx } from "../lib/cx";
import { type Plain, t } from "../lib/text";
import { useApp } from "../state/app";
import { type SettingsPage, confirm } from "../state/view";
import { EncodersPage } from "./EncodersPage";
import { HotkeysPage } from "./HotkeysPage";
import { PluginsPage } from "./PluginsPage";
import { DraftContext, useDraft } from "./draft";
import {
  AdvancedPage,
  AudioPage,
  GeneralPage,
  RecordingPage,
  StreamingPage,
  VideoPage,
} from "./pages";
import { SearchContext } from "./parts";

const PAGES: { id: SettingsPage; label: Plain; icon: LucideIcon; Page: ComponentType }[] = [
  { id: "general", label: "General", icon: Settings2, Page: GeneralPage },
  { id: "recording", label: "Recording", icon: Film, Page: RecordingPage },
  { id: "streaming", label: "Streaming", icon: Radio, Page: StreamingPage },
  { id: "video", label: "Video", icon: Monitor, Page: VideoPage },
  { id: "audio", label: "Audio", icon: AudioLines, Page: AudioPage },
  { id: "encoders", label: "Encoders", icon: Cpu, Page: EncodersPage },
  { id: "hotkeys", label: "Hotkeys", icon: Keyboard, Page: HotkeysPage },
  { id: "plugins", label: "Plugins", icon: Puzzle, Page: PluginsPage },
  { id: "advanced", label: "Advanced", icon: Wrench, Page: AdvancedPage },
];

export function SettingsDialog({ page: first, onClose }: { page: SettingsPage; onClose: () => void }) {
  const draft = useDraft();
  const profile = useApp((a) => a.profile.profile.name);
  const [page, setPage] = useState(first);
  const [search, setSearch] = useState("");
  const words = search.trim().toLowerCase();
  const shown = words ? PAGES : PAGES.filter((p) => p.id === page);
  const close = async () => {
    const leave =
      !draft.changed ||
      (await confirm({
        title: t("Discard your changes?"),
        message: t("The changed settings were not saved."),
        action: t("Discard changes"),
        danger: true,
      }));
    if (leave) onClose();
  };
  return (
    <Dialog
      title={t("Settings")}
      className="dialog-settings"
      onClose={() => void close()}
      footer={
        <>
          <p className={cx("dialog-status", !!draft.error && "field-error")} role={draft.error ? "alert" : undefined}>
            {draft.error ??
              (draft.changed ? t("You have changes that are not saved.") : t("Profile: {profile}", { profile }))}
          </p>
          <Button disabled={!draft.changed} onClick={draft.discard}>
            {t("Discard")}
          </Button>
          <Button disabled={!draft.changed} onClick={() => void draft.save()}>
            {t("Save")}
          </Button>
          <Button
            kind="primary"
            onClick={() => {
              if (!draft.changed) onClose();
              else void draft.save().then((saved) => saved && onClose());
            }}
          >
            {draft.changed ? t("Save and close") : t("Close")}
          </Button>
        </>
      }
    >
      <nav className="settings-nav" aria-label={t("Settings pages")}>
        <label className="search">
          <Search size={14} aria-hidden />
          <input
            type="search"
            className="input"
            placeholder={t("Search settings")}
            aria-label={t("Search settings")}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape" && search) {
                e.preventDefault();
                e.stopPropagation();
                setSearch("");
              }
            }}
          />
        </label>
        {PAGES.map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            type="button"
            data-autofocus={!words && id === page ? true : undefined}
            aria-current={!words && id === page ? "page" : undefined}
            onClick={() => {
              setSearch("");
              setPage(id);
            }}
          >
            <Icon size={15} aria-hidden />
            {t(label)}
          </button>
        ))}
      </nav>
      <SearchContext value={words}>
        <DraftContext value={draft}>
          {/* A new page starts at its top. */}
          <div key={words ? "search" : page} className="settings-page" tabIndex={-1}>
            {shown.map(({ id, label, Page }) => (
              <section key={id} className="settings-section" aria-label={t(label)}>
                <h3>{t(label)}</h3>
                <Page />
              </section>
            ))}
            {words && <p className="settings-nothing">{t("No setting matches “{search}”.", { search: search.trim() })}</p>}
          </div>
        </DraftContext>
      </SearchContext>
    </Dialog>
  );
}
