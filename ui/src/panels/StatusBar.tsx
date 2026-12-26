import { bytes, count, fps, percent } from "../lib/format";
import { cx } from "../lib/cx";
import { lostPictures } from "../lib/streaming";
import { useApp } from "../state/app";
import { useLateNow, useStatus } from "../state/status";
import { openDialog } from "../state/view";

/** Measurements at the lower edge of the window. */
export function StatusBar() {
  const status = useStatus((s) => s);
  const target = useApp((a) => a.profile.profile.video.fps);
  const warnBelow = useApp((a) => a.settings.disk_warning_mb) * 1024 * 1024;
  const testing = useApp((a) => a.encoders.testing);
  const late = useLateNow();
  if (!status) return <footer className="statusbar" aria-label="Status" />;
  const { graphics } = status.engine;
  const { load, free_bytes: free } = status;
  const outputs = [status.recorder.recording?.output, status.streamer.stream?.output, status.replay.output];
  const encoder = outputs.reduce((sum, output) => sum + (output?.dropped ?? 0), 0);
  const network = lostPictures(status.streamer.stream);
  const wanted = target.num / target.den;
  const slow = graphics.problem === null && graphics.fps > 0 && graphics.fps < wanted * 0.95;
  return (
    <footer className="statusbar" aria-label="Status">
      <button
        type="button"
        data-tip="Show performance"
        onClick={() => openDialog({ type: "diagnostics", tab: "performance" })}
      >
        <span className={cx(slow && "is-bad")}>
          {graphics.fps.toFixed(0)} of {fps(target)} fps
        </span>
        <span className={cx(late && "is-warn")}>
          {count(graphics.lagged, "late frame")}
        </span>
        <span className={cx(encoder > 0 && "is-bad")}>{encoder} dropped by encoder</span>
        <span className={cx(network > 0 && "is-bad")}>{network} dropped by network</span>
      </button>
      <span className="spacer" />
      {testing && <span role="status">Testing encoders</span>}
      {load && (
        <>
          <span data-tip={`All programs together: ${percent(load.cpu_total)}`}>
            CPU {percent(load.cpu_app)}
          </span>
          {load.gpu_render !== null && <span>GPU {percent(load.gpu_render)}</span>}
          <span>{bytes(load.memory_app_mb * 1024 * 1024)} memory</span>
        </>
      )}
      {free !== null && (
        <span className={cx(free < warnBelow && "is-bad")}>{bytes(free)} free</span>
      )}
    </footer>
  );
}
