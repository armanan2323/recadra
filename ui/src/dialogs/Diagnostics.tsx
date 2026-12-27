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
import { bytes, count, kbps, number, percent, size, withUnit } from "../lib/format";
import { lostPictures } from "../lib/streaming";
import { type Plain, t } from "../lib/text";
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
  if (!status) return <p className="form-note">{t("No measurements yet.")}</p>;
  const { graphics, mixer } = status.engine;
  const { load } = status;
  const outputs = [
    { title: t("Recording"), output: status.recorder.recording?.output, lost: null },
    {
      title: t("Stream"),
      output: status.streamer.stream?.output,
      lost: lostPictures(status.streamer.stream),
    },
    { title: t("Replay"), output: status.replay.output ?? undefined, lost: null },
  ];
  return (
    <div className="performance">
      <Facts title={t("Picture")}>
        <Fact label={t("Graphics card")}>{graphics.adapter || t("None")}</Fact>
        <Fact label={t("Canvas")}>{size(graphics.canvas)}</Fact>
        <Fact label={t("Speed")}>{withUnit(number(graphics.fps, 1), "fps")}</Fact>
        <Fact label={t("Time per frame")}>{withUnit(number(graphics.frame_ms, 1), "ms")}</Fact>
        <Fact label={t("Late frames")} bad={late}>
          {graphics.lagged}
        </Fact>
      </Facts>
      <Facts title={t("Sound")}>
        <Fact label={t("Mixed blocks")}>{mixer.blocks}</Fact>
        <Fact label={t("Device too late")} bad={mixer.underruns > 0}>
          {count(mixer.underruns, "time")}
        </Fact>
        <Fact label={t("Computer too slow")} bad={mixer.skipped > 0}>
          {count(mixer.skipped, "block")}
        </Fact>
        <Fact label={t("Output too slow")} bad={mixer.rejected > 0}>
          {count(mixer.rejected, "block")}
        </Fact>
      </Facts>
      <Facts title={t("Computer")}>
        {load ? (
          <>
            <Fact label={t("Processor")}>
              {t("{own}, all programs {all}", { own: percent(load.cpu_app), all: percent(load.cpu_total) })}
            </Fact>
            <Fact label={t("Memory")}>
              {t("{used}, {free} free", {
                used: bytes(load.memory_app_mb * 1024 * 1024),
                free: bytes(load.memory_free_mb * 1024 * 1024),
              })}
            </Fact>
            <Fact label={t("Graphics")}>
              {load.gpu_render === null ? t("Not reported") : percent(load.gpu_render)}
            </Fact>
            <Fact label={t("Video encoder")}>
              {load.gpu_encode === null ? t("Not reported") : percent(load.gpu_encode)}
            </Fact>
          </>
        ) : (
          <Fact label={t("Load")}>{t("Not measured yet")}</Fact>
        )}
      </Facts>
      {outputs.map(
        ({ title, output, lost }) =>
          output && (
            <Facts key={title} title={title}>
              <Fact label={t("Encoder")}>{output.encoder}</Fact>
              <Fact label={t("Time per frame")}>
                {withUnit(number(output.encode_ms, 1), "ms")}
              </Fact>
              <Fact label={t("Waiting frames")} bad={output.queue > output.queue_limit / 2}>
                {t("{part} of {all}", { part: output.queue, all: output.queue_limit })}
              </Fact>
              <Fact label={t("Encoded")}>
                {count(output.frames, "frame")}, {kbps(output.kbps)}
              </Fact>
              <Fact label={t("Dropped")} bad={output.dropped > 0}>
                {count(output.dropped, "frame")}
              </Fact>
              {lost !== null && (
                <Fact label={t("Dropped by network")} bad={lost > 0}>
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
          label={t("Least important messages to show")}
          value={level}
          options={[
            { value: "error", label: t("Errors") },
            { value: "warn", label: t("Warnings and errors") },
            { value: "info", label: t("Information and above") },
            { value: "debug", label: t("Details and above") },
            { value: "trace", label: t("Everything") },
          ]}
          onChange={setLevel}
        />
        <TextInput
          type="search"
          aria-label={t("Search the log")}
          placeholder={t("Search the log")}
          value={search}
          onChange={setSearch}
        />
        <Toggle label={t("Follow")} checked={follow} onChange={setFollow} />
        <span className="spacer" />
        <Button icon={Save} onClick={() => void attempt(commands.exportLog())}>
          {t("Save as file")}
        </Button>
        <Button icon={FolderOpen} onClick={() => void attempt(commands.openLogsFolder())}>
          {t("Open folder")}
        </Button>
      </div>
      <div ref={list} className="log-lines" role="log" tabIndex={0} aria-label={t("Log")}>
        {shown.length === 0 && <p className="form-note">{t("No messages match.")}</p>}
        {shown.map((e) => (
          <div key={e.seq} className={cx("log-line", `log-${e.level}`)} translate="no">
            <time>{e.time.slice(11)}</time>
            <span className="log-level">{e.level}</span>
            <span className="log-message">{e.message}</span>
            <span className="log-target">{e.target}</span>
          </div>
        ))}
      </div>
      <p className="form-note">
        {found.length > shown.length &&
          `${t("The last {shown} of {all} messages.", { shown: shown.length, all: found.length })} `}
        {t("Stream keys and the name of your user folder never appear here.")}
      </p>
    </div>
  );
}

function Report() {
  const report = useLoaded(commands.diagnostics);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(report.value ?? "");
      showNotice({ level: "success", message: t("Report copied."), detail: null, action: null });
    } catch (error) {
      showError(error);
    }
  };
  return (
    <div className="log">
      <div className="log-bar">
        <p className="form-note">
          {t("Describes this computer and the state of Recadra. It stays here unless you share it.")}
        </p>
        <span className="spacer" />
        <Button icon={RefreshCw} onClick={report.reload}>
          {t("Refresh")}
        </Button>
        <Button icon={Copy} disabled={!report.value} onClick={() => void copy()}>
          {t("Copy")}
        </Button>
        <Button icon={Save} onClick={() => void attempt(commands.exportDiagnostics())}>
          {t("Save as file")}
        </Button>
      </div>
      <pre
        className="report"
        tabIndex={0}
        aria-label={t("Diagnostics report")}
        translate={report.value ? "no" : undefined}
      >
        {report.error ?? report.value ?? t("Collecting information")}
      </pre>
    </div>
  );
}

const TABS: { id: DiagnosticsTab; label: Plain }[] = [
  { id: "performance", label: "Performance" },
  { id: "log", label: "Log" },
  { id: "report", label: "Report" },
];

export function DiagnosticsDialog({ tab: first, onClose }: { tab: DiagnosticsTab; onClose: () => void }) {
  const [tab, setTab] = useState(first);
  const tabs = TABS.map(({ id, label }) => ({ id, label: t(label) }));
  return (
    <Dialog title={t("Diagnostics")} className="dialog-diagnostics" onClose={onClose}>
      <Tabs label={t("Diagnostics")} tabs={tabs} active={tab} onChange={setTab} />
      <div role="tabpanel" className="diagnostics-panel" aria-label={tabs.find(({ id }) => id === tab)?.label}>
        {tab === "performance" ? <Performance /> : tab === "log" ? <LogViewer /> : <Report />}
      </div>
    </Dialog>
  );
}
