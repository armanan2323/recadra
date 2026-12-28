import { createContext, useCallback, useContext, useMemo, useState } from "react";
import type { AppSettings } from "../bindings/AppSettings";
import type { Profile } from "../bindings/Profile";
import type { StreamServer } from "../bindings/StreamServer";
import * as commands from "../bindings/commands";
import { app, useApp } from "../state/app";
import { errorText } from "../state/notices";

type Sections = Pick<Profile, "video" | "audio" | "recording" | "streaming">;
type Keys = { [K in StreamServer]?: string | undefined };

/** Settings while they are being edited. Nothing changes before they are saved. */
export interface Draft {
  settings: AppSettings;
  profile: Profile;
  setSettings: (change: Partial<AppSettings>) => void;
  setSection: <K extends keyof Sections>(section: K, change: Partial<Sections[K]>) => void;
  /** New stream keys in the fields that are open. No profile contains them, only Windows gets them. */
  keys: Keys;
  /** Changes the key in the field of a server. Without a key, the field is closed. */
  setKey: (server: StreamServer, key?: string) => void;
  /** Saves one key at once, without the other changes. */
  saveKey: (server: StreamServer) => Promise<void>;
  /** The addresses that the saved keys were entered for, as far as this window knows. */
  keysFor: Record<StreamServer, string>;
  changed: boolean;
  error: string | null;
  /** Returns whether everything was saved. */
  save: () => Promise<boolean>;
  discard: () => void;
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** Only what the user has changed is kept, so that newer values of the rest win. */
interface Changes {
  settings: Partial<AppSettings>;
  profile: { [K in keyof Sections]?: Partial<Sections[K]> };
}
const NOTHING: Changes = { settings: {}, profile: {} };

const withSettings = (base: AppSettings, changes: Changes): AppSettings => ({
  ...base,
  ...changes.settings,
});

const withSections = (base: Profile, { profile: c }: Changes): Profile => ({
  ...base,
  video: { ...base.video, ...c.video },
  audio: { ...base.audio, ...c.audio },
  recording: { ...base.recording, ...c.recording },
  streaming: { ...base.streaming, ...c.streaming },
});

const addresses = ({ streaming }: Profile): Record<StreamServer, string> => ({
  first: streaming.server,
  second: streaming.second.server,
});

export function useDraft(): Draft {
  const savedSettings = useApp((a) => a.settings);
  const savedProfile = useApp((a) => a.profile.profile);
  const [changes, setChanges] = useState<Changes>(NOTHING);
  const [keys, setKeys] = useState<Keys>({});
  // Windows only stores the keys themselves, so this is known as long as the window is open.
  const [keysFor, setKeysFor] = useState(() => addresses(savedProfile));
  const [error, setError] = useState<string | null>(null);
  const settings = useMemo(() => withSettings(savedSettings, changes), [savedSettings, changes]);
  const profile = useMemo(() => withSections(savedProfile, changes), [savedProfile, changes]);
  const setSettings = useCallback<Draft["setSettings"]>((change) => {
    setError(null);
    setChanges((c) => ({ ...c, settings: { ...c.settings, ...change } }));
  }, []);
  const setSection = useCallback<Draft["setSection"]>((section, change) => {
    setError(null);
    setChanges((c) => ({
      ...c,
      profile: { ...c.profile, [section]: { ...c.profile[section], ...change } },
    }));
  }, []);
  const setKey = useCallback<Draft["setKey"]>((server, key) => {
    setError(null);
    setKeys((k) => ({ ...k, [server]: key }));
  }, []);
  const saveKey = async (server: StreamServer) => {
    await commands.setStreamKey(server, (keys[server] ?? "").trim());
    setKey(server);
    setKeysFor((known) => ({ ...known, [server]: addresses(profile)[server] }));
  };
  // The field of a server that was switched off again is not visible any more.
  const visible: StreamServer[] = profile.streaming.second.enabled ? ["first", "second"] : ["first"];
  const entered = visible.filter((server) => keys[server]?.trim());
  const save = async () => {
    try {
      if (!same(profile, savedProfile)) {
        await commands.setProfile(withSections(app().profile.profile, changes));
        // If the other part fails, this one must not be saved again.
        setChanges((c) => ({ ...c, profile: {} }));
      }
      // After the address, because a new key does not fit to the old one if the new one is refused.
      for (const server of entered) await saveKey(server);
      if (!same(settings, savedSettings)) {
        await commands.setSettings(withSettings(app().settings, changes));
      }
      setChanges(NOTHING);
      setKeys({});
      setError(null);
      return true;
    } catch (problem) {
      setError(errorText(problem));
      return false;
    }
  };
  return {
    settings,
    profile,
    setSettings,
    setSection,
    keys,
    setKey,
    saveKey,
    keysFor,
    changed: !same(settings, savedSettings) || !same(profile, savedProfile) || entered.length > 0,
    error,
    save,
    discard: () => {
      setChanges(NOTHING);
      setKeys({});
      setError(null);
    },
  };
}

export const DraftContext = createContext<Draft | null>(null);

export function useSettingsDraft(): Draft {
  const draft = useContext(DraftContext);
  if (!draft) throw new Error("Settings are only available inside the settings window.");
  return draft;
}
