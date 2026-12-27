import { bytes, count, fps, percent } from "../lib/format";
import { cx } from "../lib/cx";
import { lostPictures } from "../lib/streaming";
import { t } from "../lib/text";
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
  if (!status) return <footer className="statusbar" aria-label={t("Status")} />;
  const { graphics } = status.engine;
  const { load, free_bytes: free } = status;
  const outputs = [status.recorder.recording?.output, status.streamer.stream?.output, status.replay.output];
  const encoder = outputs.reduce((sum, output) => sum + (output?.dropped ?? 0), 0);
  const network = lostPictures(status.streamer.stream);
  const wanted = target.num / target.den;
  const slow = graphics.problem === null && graphics.fps > 0 && graphics.fps < wanted * 0.95;
  return (
    <footer className="statusbar" aria-label={t("Status")}>
      <button
        type="button"
        data-tip={t("Show performance")}
        onClick={() => openDialog({ type: "diagnostics", tab: "performance" })}
      >
        <span className={cx(slow && "is-bad")}>
          {t("{now} of {wanted} fps", { now: graphics.fps.toFixed(0), wanted: fps(target) })}
        </span>
        <span className={cx(late && "is-warn")}>
          {count(graphics.lagged, "late frame")}
        </span>
        <span className={cx(encoder > 0 && "is-bad")}>{t("{count} dropped by encoder", { count: encoder })}</span>
        <span className={cx(network > 0 && "is-bad")}>{t("{count} dropped by network", { count: network })}</span>
      </button>
      <span className="spacer" />
      {testing && <span role="status">{t("Testing encoders")}</span>}
      {load && (
        <>
          <span data-tip={t("All programs together: {load}", { load: percent(load.cpu_total) })}>
            {t("CPU {load}", { load: percent(load.cpu_app) })}
          </span>
          {load.gpu_render !== null && <span>{t("GPU {load}", { load: percent(load.gpu_render) })}</span>}
          <span>{t("{size} memory", { size: bytes(load.memory_app_mb * 1024 * 1024) })}</span>
        </>
      )}
      {free !== null && (
        <span className={cx(free < warnBelow && "is-bad")}>{t("{size} free", { size: bytes(free) })}</span>
      )}
    </footer>
  );
}
