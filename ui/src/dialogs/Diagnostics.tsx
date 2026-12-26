import { Copy, FolderOpen, RefreshCw, Save } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import type { LogEntry } from "../bindings/LogEntry";
import type { LogLevel } from "../bindings/LogLevel";
import * as commands from "../bindings/commands";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Tabs } from "../components/Tabs";
import { Select, TextInput, Toggle } from "../components/fields";
import { cx } from "../lib/cx";
import { bytes, count, kbps, percent, size } from "../lib/format";
import { lostPictures } from "../lib/streaming";
import { useLoaded } from "../state/loaded";
import { attempt, showError, showNotice } from "../state/notices";
import { useLateNow, useStatus } from "../state/status";
import type { DiagnosticsTab } from "../state/view";
import { Fact } from "../panels/Session";

function Facts({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="performance-group" aria-label={title}>
      <h3>{title}</h3>
      <dl className="facts">{children}</dl>
    </section>
  );
}

function Performance() {
  const status = useStatus((s) => s);
  const late = useLateNow();
  if (!status) return <p className="form-note">No measurements yet.</p>;
  const { graphics, mixer } = status.engine;
  const { load } = status;
  const outputs = [
    { title: "Recording", output: status.recorder.recording?.output, lost: null },
    {
      title: "Stream",
      output: status.streamer.stream?.output,
      lost: lostPictures(status.streamer.stream),
    },
    { title: "Replay", output: status.replay.output ?? undefined, lost: null },
  ];
  return (
    <div className="performance">
      <Facts title="Picture">
        <Fact label="Graphics card">{graphics.adapter || "None"}</Fact>
        <Fact label="Canvas">{size(graphics.canvas)}</Fact>
        <Fact label="Speed">{graphics.fps.toFixed(1)} fps</Fact>
        <Fact label="Time per frame">{graphics.frame_ms.toFixed(1)} ms</Fact>
        <Fact label="Late frames" bad={late}>
          {graphics.lagged}
        </Fact>
      </Facts>
      <Facts title="Sound">
        <Fact label="Mixed blocks">{mixer.blocks}</Fact>
        <Fact label="Device too late" bad={mixer.underruns > 0}>
          {count(mixer.underruns, "time")}
        </Fact>
        <Fact label="Computer too slow" bad={mixer.skipped > 0}>
          {count(mixer.skipped, "block")}
        </Fact>
        <Fact label="Output too slow" bad={mixer.rejected > 0}>
          {count(mixer.rejected, "block")}
        </Fact>
      </Facts>
      <Facts title="Computer">
        {load ? (
          <>
            <Fact label="Processor">
              {percent(load.cpu_app)}, all programs {percent(load.cpu_total)}
            </Fact>
            <Fact label="Memory">
              {bytes(load.memory_app_mb * 1024 * 1024)}, {bytes(load.memory_free_mb * 1024 * 1024)}{" "}
              free
            </Fact>
            <Fact label="Graphics">
              {load.gpu_render === null ? "Not reported" : percent(load.gpu_render)}
            </Fact>
            <Fact label="Video encoder">
              {load.gpu_encode === null ? "Not reported" : percent(load.gpu_encode)}
            </Fact>
          </>
        ) : (
          <Fact label="Load">Not measured yet</Fact>
        )}
      </Facts>
      {outputs.map(
        ({ title, output, lost }) =>
          output && (
            <Facts key={title} title={title}>
              <Fact label="Encoder">{output.encoder}</Fact>
              <Fact label="Time per frame">{output.encode_ms.toFixed(1)} ms</Fact>
              <Fact label="Waiting frames" bad={output.queue > output.queue_limit / 2}>
                {output.queue} of {output.queue_limit}
              </Fact>
              <Fact label="Encoded">
                {count(output.frames, "frame")}, {kbps(output.kbps)}
              </Fact>
              <Fact label="Dropped" bad={output.dropped > 0}>
                {count(output.dropped, "frame")}
              </Fact>
              {lost !== null && (
                <Fact label="Dropped by network" bad={lost > 0}>
                  {count(lost, "frame")}
                </Fact>
              )}
            </Facts>
          ),
      )}
    </div>
  );
}

const LEVELS: LogLevel[] = ["error", "warn", "info", "debug", "trace"];
const MAX_KEPT = 5000;
const MAX_SHOWN = 600;

function LogViewer() {
  const [entries, setEntries] = useState<LogEntry[]>([]);
  const [level, setLevel] = useState<LogLevel>("info");
  const [search, setSearch] = useState("");
  const [follow, setFollow] = useState(true);
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let stopped = false;
    let last = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const read = async () => {
      try {
        const fresh = await commands.logs(last);
        if (stopped) return;
        last = fresh.at(-1)?.seq ?? last;
        if (fresh.length > 0) setEntries((old) => [...old, ...fresh].slice(-MAX_KEPT));
      } catch (error) {
        showError(error);
        return;
      }
      timer = setTimeout(() => void read(), 700);
    };
    void read();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, []);
  const words = search.trim().toLowerCase();
  const found = entries.filter(
    (e) =>
      LEVELS.indexOf(e.level) <= LEVELS.indexOf(level) &&
      (!words || `${e.target} ${e.message}`.toLowerCase().includes(words)),
  );
  const shown = found.slice(-MAX_SHOWN);
  const newest = shown.at(-1)?.seq;
  useEffect(() => {
    if (follow && list.current) list.current.scrollTop = list.current.scrollHeight;
  }, [follow, newest]);
  return (
    <div className="log">
      <div className="log-bar">
        <Select
          label="Least important messages to show"
          value={level}
          options={[
            { value: "error", label: "Errors" },
            { value: "warn", label: "Warnings and errors" },
            { value: "info", label: "Information and above" },
            { value: "debug", label: "Details and above" },
            { value: "trace", label: "Everything" },
          ]}
          onChange={setLevel}
        />
        <TextInput
          type="search"
          aria-label="Search the log"
          placeholder="Search the log"
          value={search}
          onChange={setSearch}
        />
        <Toggle label="Follow" checked={follow} onChange={setFollow} />
        <span className="spacer" />
        <Button icon={Save} onClick={() => void attempt(commands.exportLog())}>
          Save as file
        </Button>
        <Button icon={FolderOpen} onClick={() => void attempt(commands.openLogsFolder())}>
          Open folder
        </Button>
      </div>
      <div ref={list} className="log-lines" role="log" tabIndex={0} aria-label="Log">
        {shown.length === 0 && <p className="form-note">No messages match.</p>}
        {shown.map((e) => (
          <div key={e.seq} className={cx("log-line", `log-${e.level}`)}>
            <time>{e.time.slice(11)}</time>
            <span className="log-level">{e.level}</span>
            <span className="log-message">{e.message}</span>
            <span className="log-target">{e.target}</span>
          </div>
        ))}
      </div>
      <p className="form-note">
        {found.length > shown.length && `The last ${shown.length} of ${found.length} messages. `}
        Stream keys and the name of your user folder never appear here.
      </p>
    </div>
  );
}

function Report() {
  const report = useLoaded(commands.diagnostics);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(report.value ?? "");
      showNotice({ level: "success", message: "Report copied.", detail: null, action: null });
    } catch (error) {
      showError(error);
    }
  };
  return (
    <div className="log">
      <div className="log-bar">
        <p className="form-note">
          Describes this computer and the state of Recadra. It stays here unless you share it.
        </p>
        <span className="spacer" />
        <Button icon={RefreshCw} onClick={report.reload}>
          Refresh
        </Button>
        <Button icon={Copy} disabled={!report.value} onClick={() => void copy()}>
          Copy
        </Button>
        <Button icon={Save} onClick={() => void attempt(commands.exportDiagnostics())}>
          Save as file
        </Button>
      </div>
      <pre className="report" tabIndex={0} aria-label="Diagnostics report">
        {report.error ?? report.value ?? "Collecting information"}
      </pre>
    </div>
  );
}

const TABS: { id: DiagnosticsTab; label: string }[] = [
  { id: "performance", label: "Performance" },
  { id: "log", label: "Log" },
  { id: "report", label: "Report" },
];

export function DiagnosticsDialog({ tab: first, onClose }: { tab: DiagnosticsTab; onClose: () => void }) {
  const [tab, setTab] = useState(first);
  return (
    <Dialog title="Diagnostics" className="dialog-diagnostics" onClose={onClose}>
      <Tabs label="Diagnostics" tabs={TABS} active={tab} onChange={setTab} />
      <div role="tabpanel" className="diagnostics-panel" aria-label={TABS.find((t) => t.id === tab)?.label}>
        {tab === "performance" ? <Performance /> : tab === "log" ? <LogViewer /> : <Report />}
      </div>
    </Dialog>
  );
}
