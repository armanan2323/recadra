import { useEffect, useRef, useState } from "react";
import { MenuLayer } from "./components/Menu";
import { Notices } from "./components/Notices";
import { Splitter } from "./components/Splitter";
import { Tabs } from "./components/Tabs";
import { Tooltips } from "./components/Tooltips";
import { Dialogs } from "./dialogs/Dialogs";
import { Inspector } from "./inspector/Inspector";
import { useShortcuts } from "./lib/shortcuts";
import { t } from "./lib/text";
import { Mixer } from "./panels/Mixer";
import { ScenesPanel } from "./panels/ScenesPanel";
import { Session } from "./panels/Session";
import { SourcesPanel } from "./panels/SourcesPanel";
import { Stage } from "./panels/Stage";
import { StatusBar } from "./panels/StatusBar";
import { TopBar } from "./panels/TopBar";
import { Transport } from "./panels/Transport";
import { useApp } from "./state/app";
import { useApplyTheme } from "./state/theme";
import { DEFAULT_SIZES, openDialog, resizePanels, savePanelSizes, useView } from "./state/view";

const LIMITS = { left: [190, 420], right: [264, 460], bottom: [150, 420] } as const;
/** The preview keeps at least this much room. */
const MIN_CENTER = { width: 320, height: 160 };

/** Space for the panels between the menu and the status bar. */
function useWorkspace() {
  const element = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: window.innerWidth, height: window.innerHeight });
  useEffect(() => {
    if (!element.current) return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry) setSize({ width: entry.contentRect.width, height: entry.contentRect.height });
    });
    observer.observe(element.current);
    return () => observer.disconnect();
  }, []);
  return { element, size };
}

const clamp = (value: number, min: number, max: number) => Math.max(min, Math.min(max, value));

export function App() {
  useApplyTheme();
  useShortcuts();
  // Another language changes every text, so everything is drawn again.
  useApp((a) => a.settings.language);
  const setupFinished = useApp((a) => a.settings.setup_finished);
  useEffect(() => {
    if (!setupFinished) openDialog({ type: "welcome" });
  }, [setupFinished]);
  const sizes = useView((v) => v.sizes);
  const side = useView((v) => v.side);
  const busy = useView((v) => v.dialogs.length > 0);
  const { element, size } = useWorkspace();

  // Panels give way in small windows, but their chosen sizes are kept.
  const room = size.width - MIN_CENTER.width;
  const right = clamp(sizes.right, LIMITS.right[0], Math.max(LIMITS.right[0], room - LIMITS.left[0]));
  const left = clamp(sizes.left, LIMITS.left[0], Math.max(LIMITS.left[0], room - right));
  const maxBottom = Math.max(LIMITS.bottom[0], size.height - MIN_CENTER.height);
  const bottom = clamp(sizes.bottom, LIMITS.bottom[0], maxBottom);
  const scenes = clamp(sizes.scenes, 0.15, 0.85) * size.height;
  return (
    <>
      <div className="app" inert={busy}>
        <TopBar />
        <main
          ref={element}
          className="workspace"
          style={{ gridTemplateColumns: `${left}px minmax(0, 1fr) ${right}px` }}
        >
          <div className="column" style={{ gridTemplateRows: `${scenes}px minmax(0, 1fr)` }}>
            <ScenesPanel />
            <SourcesPanel />
            <Splitter
              label={t("Height of the scene list")}
              axis="y"
              value={scenes}
              min={size.height * 0.15}
              max={size.height * 0.85}
              onChange={(value) => resizePanels({ scenes: value / size.height })}
              onDone={savePanelSizes}
              onReset={() => resizePanels({ scenes: DEFAULT_SIZES.scenes })}
            />
          </div>
          <div className="column column-center" style={{ gridTemplateRows: `minmax(0, 1fr) ${bottom}px` }}>
            <Stage />
            <Mixer />
            <Splitter
              label={t("Height of the audio mixer")}
              axis="y"
              value={bottom}
              min={LIMITS.bottom[0]}
              max={Math.min(LIMITS.bottom[1], maxBottom)}
              reversed
              onChange={(value) => resizePanels({ bottom: value })}
              onDone={savePanelSizes}
              onReset={() => resizePanels({ bottom: DEFAULT_SIZES.bottom })}
            />
            <Splitter
              label={t("Width of scenes and sources")}
              axis="x"
              value={left}
              min={LIMITS.left[0]}
              max={Math.min(LIMITS.left[1], room - right)}
              onChange={(value) => resizePanels({ left: value })}
              onDone={savePanelSizes}
              onReset={() => resizePanels({ left: DEFAULT_SIZES.left })}
            />
          </div>
          <aside className="side" aria-label={t("Controls")}>
            <Transport />
            <Tabs
              label={t("Session or source")}
              tabs={[
                { id: "session", label: t("Session") },
                { id: "source", label: t("Source") },
              ]}
              active={side}
              onChange={(value) => useView.setState({ side: value })}
            />
            <div className="side-body">{side === "source" ? <Inspector /> : <Session />}</div>
            <Splitter
              label={t("Width of the controls")}
              axis="x"
              value={right}
              min={LIMITS.right[0]}
              max={Math.min(LIMITS.right[1], room - left)}
              reversed
              onChange={(value) => resizePanels({ right: value })}
              onDone={savePanelSizes}
              onReset={() => resizePanels({ right: DEFAULT_SIZES.right })}
            />
          </aside>
        </main>
        <StatusBar />
      </div>
      <Dialogs />
      <Notices />
      <MenuLayer />
      <Tooltips />
    </>
  );
}
