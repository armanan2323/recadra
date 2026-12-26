import { Ellipsis, FolderOpen, Play, RotateCw, Scissors } from "lucide-react";
import type { ReactNode } from "react";
import type { RecordingEntry } from "../bindings/RecordingEntry";
import type { ServerStatus } from "../bindings/ServerStatus";
import type { TransitionKind } from "../bindings/TransitionKind";
import type { TransitionSettings } from "../bindings/TransitionSettings";
import * as commands from "../bindings/commands";
import { Button, IconButton } from "../components/Button";
import { Jobs } from "../components/Jobs";
import { type MenuEntry, MenuIconButton } from "../components/Menu";
import { ColorInput, Field, NumberInput, Select } from "../components/fields";
import { cx } from "../lib/cx";
import { CONTAINERS, encoderLabel, encoderName, recordingTime } from "../lib/encoding";
import { bytes, count, dateTime, duration, fileName, fps, kbps, roughTime, size } from "../lib/format";
import { destinations } from "../lib/streaming";
import { useApp } from "../state/app";
import { useLive } from "../state/live";
import { attempt } from "../state/notices";
import { useStatus } from "../state/status";
import { openDialog } from "../state/view";

/** One line of facts. */
export function Fact({ label, bad, children }: { label: string; bad?: boolean; children: ReactNode }) {
  return (
    <div className="fact">
      <dt>{label}</dt>
      <dd className={cx(bad && "is-bad")}>{children}</dd>
    </div>
  );
}

function RecordingFacts() {
  const profile = useApp((a) => a.profile.profile);
  const encoders = useApp((a) => a.encoders);
  const recording = useStatus((s) => s?.recorder.recording ?? null);
  const free = useStatus((s) => s?.free_bytes ?? null);
  if (recording) {
    const { output, path, free_bytes, low_space } = recording;
    const seconds = recordingTime(profile, free_bytes, output.kbps);
    return (
      <dl className="facts">
        <Fact label="File">
          <span className="clip" data-tip={path}>
            {fileName(path)}
          </span>
        </Fact>
        <Fact label="Size">
          {bytes(output.bytes)}, {kbps(output.kbps)}
        </Fact>
        <Fact label="Encoder">{encoderLabel(output.encoder, encoders)}</Fact>
        <Fact label="Dropped" bad={output.dropped > 0}>
          {count(output.dropped, "frame")}
        </Fact>
        {free_bytes > 0 && (
          <Fact label="Free space" bad={low_space}>
            {bytes(free_bytes)}
            {seconds !== null && output.duration_ms > 5000 && `, ${roughTime(seconds)}`}
          </Fact>
        )}
      </dl>
    );
  }
  const { recording: settings, video } = profile;
  const pictures = { size: settings.size ?? video.output, fps: video.fps };
  const seconds = free === null ? null : recordingTime(profile, free);
  return (
    <dl className="facts">
      <Fact label="Format">
        {CONTAINERS[settings.container]}, {size(pictures.size)}, {fps(pictures.fps)} fps
      </Fact>
      <Fact label="Encoder">{encoderName(settings.video, encoders, pictures)}</Fact>
      {free !== null && (
        <Fact label="Free space">
          {bytes(free)}
          {seconds !== null && `, ${roughTime(seconds)}`}
        </Fact>
      )}
    </dl>
  );
}

/** What is in memory. Nothing while the replay is off. */
function ReplayFacts() {
  const encoders = useApp((a) => a.encoders);
  const replay = useStatus((s) => s?.replay);
  const output = replay?.output;
  if (!output) return null;
  return (
    <section aria-label="Replay">
      <h3>Replay</h3>
      <dl className="facts">
        <Fact label="In memory">
          {duration(replay.length_ms)}, {bytes(replay.memory_bytes)}
        </Fact>
        <Fact label="Encoder">{encoderLabel(output.encoder, encoders)}</Fact>
        <Fact label="Dropped" bad={output.dropped > 0}>
          {count(output.dropped, "frame")}
        </Fact>
      </dl>
    </section>
  );
}

/** One of the places that get the stream. */
function ServerFacts({ label, server }: { label: string; server: ServerStatus }) {
  const { address, network, secure } = server;
  const waiting = network.phase === "reconnecting";
  const interrupted = waiting || network.phase === "failed";
  return (
    <section className="stream-part" aria-label={label}>
      <dl className="facts">
        <Fact label={label}>
          <span className="clip" data-tip={address}>
            {address}
          </span>
        </Fact>
      </dl>
      {network.problem && (
        <div className="problem" role="alert">
          <p>{network.problem}</p>
          {waiting && (
            <p>
              Attempt {network.attempt} of {network.max_attempts}
              {network.retry_in_ms !== null &&
                `, next in ${Math.ceil(network.retry_in_ms / 1000)} s`}
            </p>
          )}
          {interrupted && (
            <Button icon={RotateCw} onClick={() => void attempt(commands.retryStreaming())}>
              Connect now
            </Button>
          )}
        </div>
      )}
      <dl className="facts">
        <Fact label="Connection" bad={interrupted}>
          {interrupted
            ? "Interrupted"
            : `${secure ? "Encrypted" : "Not encrypted"}, ${kbps(network.sent_kbps)}`}
        </Fact>
        <Fact label="Dropped" bad={network.dropped > 0}>
          {count(network.dropped, "frame")} by the network
        </Fact>
        {network.interruptions > 0 && (
          <Fact label="Interruptions" bad>
            {network.interruptions}
          </Fact>
        )}
        <Fact label="Send buffer" bad={network.congestion > 0.5}>
          <meter min={0} max={1} high={0.5} optimum={0} value={network.congestion}>
            {Math.round(network.congestion * 100)}%
          </meter>
        </Fact>
      </dl>
    </section>
  );
}

function StreamFacts() {
  const profile = useApp((a) => a.profile);
  const encoders = useApp((a) => a.encoders);
  const streamer = useStatus((s) => s?.streamer);
  const stream = streamer?.stream;
  if (!stream || streamer.phase === "idle") {
    const [first, second] = destinations(profile);
    const ready = first?.ready && (!second || second.ready);
    return (
      <div className="session-text">
        {ready ? (
          <p>
            Ready to stream to <span className="wrap">{first.address}</span>
            {second && (
              <>
                {" "}
                and <span className="wrap">{second.address}</span>
              </>
            )}
            .
          </p>
        ) : (
          <>
            <p>
              {first?.ready
                ? "Enter the address and the stream key of the second server to go live."
                : "Enter a server and a stream key to go live."}
            </p>
            <Button onClick={() => openDialog({ type: "settings", page: "streaming" })}>
              Set up streaming
            </Button>
          </>
        )}
      </div>
    );
  }
  const { output } = stream;
  return (
    <>
      {stream.servers.map((server, n) => (
        <ServerFacts key={n} label={n === 0 ? "Server" : "Second server"} server={server} />
      ))}
      <dl className="facts stream-part">
        <Fact label="Encoder">{encoderLabel(stream.encoder, encoders)}</Fact>
        <Fact label="Dropped" bad={output.dropped > 0}>
          {count(output.dropped, "frame")} by the encoder
        </Fact>
      </dl>
    </>
  );
}

const TRANSITIONS: Record<TransitionKind, string> = {
  cut: "Cut",
  fade: "Fade",
  fade_to_color: "Fade to color",
  slide_left: "Slide left",
  slide_right: "Slide right",
  wipe_left: "Wipe left",
  wipe_right: "Wipe right",
};

function Transition() {
  const saved = useApp((a) => a.scenes.collection.transition);
  const [transition, change] = useLive<TransitionSettings>(saved, (value) =>
    commands.edit({ type: "set_transition", transition: value }),
  );
  return (
    <>
      <Field label="Type">
        <Select
          value={transition.kind}
          options={Object.entries(TRANSITIONS).map(([value, label]) => ({
            value: value as TransitionKind,
            label,
          }))}
          onChange={(kind) => change({ ...transition, kind })}
        />
      </Field>
      {transition.kind !== "cut" && (
        <Field label="Duration">
          <NumberInput
            value={transition.duration_ms}
            onChange={(duration_ms) => change({ ...transition, duration_ms })}
            min={50}
            max={20_000}
            step={50}
            unit="ms"
          />
        </Field>
      )}
      {transition.kind === "fade_to_color" && (
        <Field label="Color">
          <ColorInput
            label="Color of the transition"
            value={transition.color}
            onChange={(color) => change({ ...transition, color })}
          />
        </Field>
      )}
    </>
  );
}

/** What can be done with a recording. */
export const recordingMenu = (entry: RecordingEntry, missing = false): MenuEntry[] => {
  const running = entry.state === "recording";
  const isMkv = entry.path.toLowerCase().endsWith(".mkv");
  return [
    {
      label: "Play",
      icon: Play,
      disabled: running || missing,
      run: () => void attempt(commands.openRecording(entry.id)),
    },
    {
      label: "Create a clip…",
      icon: Scissors,
      disabled: running || missing,
      run: () => openDialog({ type: "clip", recording: entry.id }),
    },
    {
      label: "Show in folder",
      icon: FolderOpen,
      disabled: missing,
      run: () => void attempt(commands.revealRecording(entry.id)),
    },
    "line",
    ...(isMkv
      ? [
          {
            label: "Convert to MP4",
            disabled: running || missing,
            run: () => void attempt(commands.convertRecording(entry.id)),
          },
        ]
      : []),
    {
      label: "Repair",
      disabled: running || missing,
      run: () => void attempt(commands.repairRecording(entry.id)),
    },
    "line",
    {
      label: "Remove from list",
      disabled: running,
      run: () => void attempt(commands.forgetRecording(entry.id)),
    },
  ];
};

function Recent() {
  const entries = useApp((a) => a.library.entries);
  const shown = entries.slice(0, 4);
  return (
    <>
      {shown.length === 0 ? (
        <p className="session-text">Your recordings appear here.</p>
      ) : (
        <ul className="recent">
          {shown.map((entry) => (
            <li key={entry.id}>
              <button
                type="button"
                className="recent-main"
                data-tip={entry.path}
                disabled={entry.state === "recording"}
                onClick={() => void attempt(commands.openRecording(entry.id))}
              >
                <span className="clip">{fileName(entry.path)}</span>
                <span className="recent-info">
                  {entry.state === "recording"
                    ? "Recording"
                    : `${duration(entry.duration_ms)}, ${bytes(entry.size_bytes)}`}
                  {entry.state === "interrupted" && ", interrupted"}
                  {entry.state === "failed" && ", incomplete"}
                </span>
              </button>
              <MenuIconButton
                icon={Ellipsis}
                label={`More for ${fileName(entry.path)}, ${dateTime(entry.started_at)}`}
                menuLabel="Recording"
                align="end"
                entries={() => recordingMenu(entry)}
              />
            </li>
          ))}
        </ul>
      )}
      <Jobs />
      {entries.length > 0 && (
        <Button
          kind="quiet"
          className="recent-all"
          onClick={() => openDialog({ type: "recordings" })}
        >
          All recordings
        </Button>
      )}
    </>
  );
}

export function Session() {
  return (
    <div className="session">
      <section aria-label="Recording">
        <h3>Recording</h3>
        <RecordingFacts />
      </section>
      <ReplayFacts />
      <section aria-label="Stream">
        <h3>Stream</h3>
        <StreamFacts />
      </section>
      <section aria-label="Scene transition">
        <h3>Scene transition</h3>
        <Transition />
      </section>
      <section aria-label="Recent recordings">
        <h3>
          Recent recordings
          <IconButton
            icon={FolderOpen}
            label="Open recordings folder"
            size={14}
            onClick={() => void attempt(commands.openRecordingsFolder())}
          />
        </h3>
        <Recent />
      </section>
    </div>
  );
}
