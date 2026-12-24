import { Pause, Play, RotateCcw, SkipBack, Square } from "lucide-react";
import type { ReactNode } from "react";
import type { MediaControl } from "../bindings/MediaControl";
import type { Source } from "../bindings/Source";
import type { SourceKind } from "../bindings/SourceKind";
import * as commands from "../bindings/commands";
import { Button, IconButton } from "../components/Button";
import { Tabs } from "../components/Tabs";
import { Slider } from "../components/fields";
import { duration } from "../lib/format";
import { SOURCE_TYPES, hasAudio, hasVideo, kindOf } from "../lib/sources";
import { useApp } from "../state/app";
import { useLive } from "../state/live";
import { attempt } from "../state/notices";
import { sourceStatus, useSourceState, useStatus } from "../state/status";
import { type InspectorTab, useSelected, useView } from "../state/view";
import { FiltersForm } from "./FiltersForm";
import { PositionForm } from "./PositionForm";
import { SoundForm } from "./SoundForm";
import { SourceForm } from "./SourceForm";

/** Explains why a source shows nothing, and tries it again. */
function Problem({ source }: { source: Source }) {
  const reason = useStatus((s) => {
    const status = sourceStatus(s, source.id);
    return status?.state === "waiting" || status?.state === "failed" ? status.reason : null;
  });
  if (!reason) return null;
  return (
    <div className="problem" role="alert">
      <p>{reason}</p>
      <Button icon={RotateCcw} onClick={() => void attempt(commands.reopenSource(source.id))}>
        Try again
      </Button>
    </div>
  );
}

function MediaControls({ source }: { source: Source }) {
  const media = useSourceState(source.id)?.media;
  const [position, seek] = useLive<number>(media?.position_ms ?? 0, (position_ms) =>
    commands.controlMedia(source.id, { action: "seek", position_ms: Math.round(position_ms) }),
  );
  if (!media) return null;
  const run = (action: MediaControl) => () => void attempt(commands.controlMedia(source.id, action));
  const playing = media.phase === "playing";
  return (
    <div className="media">
      <div className="button-row">
        <IconButton icon={SkipBack} label="Start over" onClick={run({ action: "restart" })} />
        <IconButton
          icon={playing ? Pause : Play}
          label={playing ? "Pause" : "Play"}
          onClick={run({ action: playing ? "pause" : "play" })}
        />
        <IconButton icon={Square} label="Stop" onClick={run({ action: "stop" })} />
        <span className="media-time">
          {duration(position)}
          {media.duration_ms > 0 && ` of ${duration(media.duration_ms)}`}
        </span>
      </div>
      {media.duration_ms > 0 && (
        <Slider
          label="Position in the file"
          valueText={duration(position)}
          value={Math.min(position, media.duration_ms)}
          onChange={seek}
          min={0}
          max={media.duration_ms}
          step={100}
        />
      )}
    </div>
  );
}

/** A page can get stuck in a way that the program does not notice. */
function PageControls({ source }: { source: Source }) {
  const shown = useStatus((s) => sourceStatus(s, source.id)?.state === "live");
  if (!shown) return null;
  return (
    <div className="button-row">
      <Button icon={RotateCcw} onClick={() => void attempt(commands.reopenSource(source.id))}>
        Load page again
      </Button>
    </div>
  );
}

function Properties({ source }: { source: Source }) {
  const [kind, change] = useLive<SourceKind>(kindOf(source), (value) =>
    commands.edit({ type: "update_source", source: source.id, kind: value }),
  );
  const uses = useApp((a) => {
    const { collection } = a.scenes;
    if (collection.global_audio.includes(source.id)) return 0;
    return collection.scenes.filter((s) => s.items.some((i) => i.source_id === source.id)).length;
  });
  return (
    <>
      <Problem source={source} />
      <SourceForm kind={kind} onChange={change} live />
      {source.type === "media" && <MediaControls source={source} />}
      {source.type === "browser" && <PageControls source={source} />}
      {uses > 1 && (
        <p className="form-note">Changes apply to all {uses} scenes that show this source.</p>
      )}
    </>
  );
}

/** Everything about the selected source, next to the preview that shows the result. */
export function Inspector() {
  const target = useSelected();
  const wanted = useView((v) => v.inspector);
  if (!target) {
    return (
      <div className="empty">
        <p>Select a source in the list or in the preview to change it.</p>
      </div>
    );
  }
  const { source, item } = target;
  const { icon: Icon, label } = SOURCE_TYPES[source.type];
  const tabs: { id: InspectorTab; label: string; content: ReactNode }[] = [
    { id: "settings", label: "Settings", content: <Properties key={source.id} source={source} /> },
    ...(item && hasVideo(source)
      ? [
          {
            id: "position" as const,
            label: "Position",
            content: <PositionForm key={item.id} item={item} source={source} />,
          },
        ]
      : []),
    { id: "filters", label: "Filters", content: <FiltersForm key={source.id} source={source} /> },
    ...(hasAudio(source)
      ? [
          {
            id: "sound" as const,
            label: "Sound",
            content: <SoundForm key={source.id} source={source} />,
          },
        ]
      : []),
  ];
  const tab = tabs.find((t) => t.id === wanted) ?? tabs[0];
  return (
    <div className="inspector">
      <header className="inspector-head">
        <Icon size={16} aria-hidden />
        <h3 className="clip">{source.name}</h3>
        <span className="inspector-type">{label === source.name ? "" : label}</span>
      </header>
      <Tabs
        label="Properties of the source"
        tabs={tabs}
        active={tab?.id ?? "settings"}
        onChange={(inspector) => useView.setState({ inspector })}
      />
      <div className="form" role="tabpanel" aria-label={tab?.label}>
        {tab?.content}
      </div>
    </div>
  );
}
