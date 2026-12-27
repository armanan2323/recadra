import { Pause, Play, Scissors, ZoomIn, ZoomOut } from "lucide-react";
import {
  type KeyboardEvent,
  type PointerEvent,
  type RefObject,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import type { ClipPicture } from "../bindings/ClipPicture";
import type { ClipSource } from "../bindings/ClipSource";
import type { Size } from "../bindings/Size";
import * as commands from "../bindings/commands";
import { Button, IconButton } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Field, Segments, Select, TextInput, Toggle } from "../components/fields";
import {
  SHORTS_LIMIT,
  type Span,
  cropOf,
  firstPart,
  lengthOf,
  moved,
  parseTime,
  pictureAddress,
  preciseTime,
  revealed,
  shareOf,
  videoAddress,
  withEnd,
  withStart,
  zoomed,
} from "../lib/clip";
import { cx } from "../lib/cx";
import { fileName, size as sizeText } from "../lib/format";
import { t } from "../lib/text";
import { useApp } from "../state/app";
import { useLoaded } from "../state/loaded";
import { attempt } from "../state/notices";

const NO_SOUND = "none";

/** Size of the pictures behind the timeline and of a single picture, for sharp screens. */
const STRIP_HEIGHT = 104;
const STILL_HEIGHT = 720;

/** Width of the timeline for its height. */
const STRIP_SHAPE = 17;

/** The clip itself is blurred in the same way. */
const BLURRED: Size = { width: 72, height: 128 };

/** A value that has been the same for a moment, for work that takes longer than a change. */
function useSettled<T>(value: T, delay: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), delay);
    return () => clearTimeout(timer);
  }, [value, delay]);
  return settled;
}

const stepOf = (event: KeyboardEvent, small: number, large: number): number => {
  const step = event.shiftKey ? large : small;
  return { ArrowLeft: -step, ArrowDown: -step, ArrowRight: step, ArrowUp: step }[event.key] ?? 0;
};

/** What a vertical clip shows of the picture. It can be moved to the sides. */
function CropFrame({
  size,
  position,
  onChange,
}: {
  size: Size;
  position: number;
  onChange: (position: number) => void;
}) {
  const drag = useRef<{ from: number; position: number } | null>(null);
  const crop = cropOf(size, position);
  const along = crop.axis === "x";
  const limit = (value: number) => Math.min(1, Math.max(0, value));
  const at = (event: PointerEvent) => (along ? event.clientX : event.clientY);
  const share = (value: number) => `${value * 100}%`;
  return (
    <div
      role="slider"
      tabIndex={0}
      aria-label={t("Part of the picture")}
      aria-orientation={along ? "horizontal" : "vertical"}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(position * 100)}
      className={cx("clip-crop", !along && "clip-crop-y")}
      style={{
        left: share(crop.left),
        top: share(crop.top),
        width: share(crop.width),
        height: share(crop.height),
      }}
      onKeyDown={(event) => {
        const step = stepOf(event, 0.01, 0.1);
        if (step === 0) return;
        event.preventDefault();
        // Down moves a tall part down, although it makes other values smaller.
        const upright = event.key === "ArrowUp" || event.key === "ArrowDown";
        onChange(limit(position + (upright && !along ? -step : step)));
      }}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { from: at(event), position };
      }}
      onPointerMove={(event) => {
        const box = event.currentTarget.parentElement?.getBoundingClientRect();
        if (!drag.current || !box) return;
        const room = along ? box.width * (1 - crop.width) : box.height * (1 - crop.height);
        if (room <= 0) return;
        onChange(limit(drag.current.position + (at(event) - drag.current.from) / room));
      }}
      onLostPointerCapture={() => {
        drag.current = null;
      }}
    />
  );
}

/** The whole picture in front of a blurred copy of itself. */
function useBlurred(video: RefObject<HTMLVideoElement | null>, shown: boolean) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const draw = useCallback((source: HTMLVideoElement | HTMLImageElement, size: Size) => {
    const crop = cropOf(size, 0.5);
    canvas.current
      ?.getContext("2d")
      ?.drawImage(
        source,
        crop.left * size.width,
        crop.top * size.height,
        crop.width * size.width,
        crop.height * size.height,
        0,
        0,
        BLURRED.width,
        BLURRED.height,
      );
  }, []);
  useEffect(() => {
    const element = video.current;
    if (!element || !shown || !("requestVideoFrameCallback" in element)) return;
    let request = 0;
    const next = () => {
      draw(element, { width: element.videoWidth, height: element.videoHeight });
      request = element.requestVideoFrameCallback(next);
    };
    if (element.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA) next();
    else request = element.requestVideoFrameCallback(next);
    return () => element.cancelVideoFrameCallback(request);
  }, [video, shown, draw]);
  return { canvas, draw };
}

interface Player {
  video: RefObject<HTMLVideoElement | null>;
  now: number;
  playing: boolean;
  /** The window cannot play this kind of file. */
  broken: boolean;
  seek: (time: number) => void;
  /** The player has found the place that it was looking for. */
  onSeeked: () => void;
  toggle: () => void;
  setPlaying: (playing: boolean) => void;
  setBroken: () => void;
}

/** Plays the recording and stops at the end of the chosen part. */
function usePlayer(part: Span): Player {
  const video = useRef<HTMLVideoElement>(null);
  const [now, setNow] = useState(part.start);
  const [playing, setPlaying] = useState(false);
  const [broken, setBroken] = useState(false);
  /** Where to go when the player has reached the place before. */
  const wanted = useRef<number | null>(null);
  useEffect(() => {
    const element = video.current;
    if (!playing || !element) return;
    const place = () => wanted.current ?? element.currentTime * 1000;
    let before = place();
    let request = 0;
    const next = () => {
      const time = place();
      // Not when the user has gone to a place behind it.
      const passed = before < part.end && time >= part.end && time - before < 1000;
      before = time;
      setNow(passed ? part.end : Math.round(time));
      if (passed) element.pause();
      else request = requestAnimationFrame(next);
    };
    request = requestAnimationFrame(next);
    return () => cancelAnimationFrame(request);
  }, [playing, part.end]);
  // Dragging asks for many places. If the player is interrupted while it reads the index at the
  // end of a file, it goes on without one and reads the whole file up to every place.
  const seek = (time: number) => {
    setNow(time);
    const element = video.current;
    if (!element) return;
    wanted.current = element.seeking ? time : null;
    if (!element.seeking) element.currentTime = time / 1000;
  };
  const onSeeked = () => {
    const element = video.current;
    // The event can come so late that the player is already on the way to the next place.
    if (!element || element.seeking || wanted.current === null) return;
    element.currentTime = wanted.current / 1000;
    wanted.current = null;
  };
  return {
    video,
    now,
    playing,
    broken,
    seek,
    onSeeked,
    toggle: () => {
      const element = video.current;
      if (!element) return;
      if (playing) {
        element.pause();
        return;
      }
      if (now === part.end) seek(part.start);
      // Nothing plays when the file cannot be read. The element reports that itself.
      element.play().catch(() => undefined);
    },
    setPlaying,
    setBroken: () => setBroken(true),
  };
}

function Stage({
  recording,
  size,
  player,
  picture,
  onPosition,
}: {
  recording: string;
  size: Size;
  player: Player;
  picture: ClipPicture;
  onPosition: (position: number) => void;
}) {
  const { video, now, broken } = player;
  const whole = picture.type === "vertical_whole";
  const { canvas, draw } = useBlurred(video, whole && !broken);
  const still = useSettled(now, 150);
  const aspect = whole ? 9 / 16 : size.width / size.height;
  return (
    <div className="clip-stage">
      <div className="clip-frame" style={{ "--aspect": aspect }}>
        {whole && <canvas ref={canvas} width={BLURRED.width} height={BLURRED.height} />}
        {broken ? (
          <img
            src={pictureAddress(recording, still, STILL_HEIGHT, true)}
            alt={t("Picture of the recording")}
            draggable={false}
            onLoad={(e) => {
              const { naturalWidth: width, naturalHeight: height } = e.currentTarget;
              if (whole) draw(e.currentTarget, { width, height });
            }}
          />
        ) : (
          <video
            ref={video}
            src={videoAddress(recording)}
            preload="auto"
            aria-label={t("Recording")}
            disablePictureInPicture
            onPlay={() => player.setPlaying(true)}
            onPause={() => player.setPlaying(false)}
            onSeeked={player.onSeeked}
            onError={player.setBroken}
            onLoadedMetadata={(e) => {
              // Without the codec for the picture, only the sound would play.
              if (e.currentTarget.videoWidth === 0) player.setBroken();
            }}
          />
        )}
        {picture.type === "vertical_part" && (
          <CropFrame size={size} position={picture.position} onChange={onPosition} />
        )}
      </div>
    </div>
  );
}

function Strip({ recording, size, view }: { recording: string; size: Size; view: Span }) {
  const shown = useSettled(view, 250);
  const count = Math.min(20, Math.ceil((STRIP_SHAPE * size.height) / size.width));
  const step = lengthOf(shown) / count;
  return (
    <div className="clip-strip" aria-hidden>
      {Array.from({ length: count }, (_, i) => {
        const start = shown.start + i * step;
        return (
          <img
            key={i}
            src={pictureAddress(recording, start + step / 2, STRIP_HEIGHT)}
            alt=""
            draggable={false}
            style={{
              left: `${shareOf(view, start) * 100}%`,
              width: `${(step / lengthOf(view)) * 100}%`,
            }}
          />
        );
      })}
    </div>
  );
}

/** One of the times that can be moved on the timeline. */
function Grip({
  label,
  className,
  time,
  view,
  duration,
  onMove,
}: {
  label: string;
  className: string;
  time: number;
  view: Span;
  duration: number;
  onMove: (time: number) => void;
}) {
  const share = shareOf(view, time);
  return (
    <div
      role="slider"
      tabIndex={0}
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={duration}
      aria-valuenow={Math.round(time)}
      aria-valuetext={preciseTime(time)}
      className={cx("clip-grip", className, (share < 0 || share > 1) && "clip-grip-away")}
      style={{ left: `${Math.min(1, Math.max(0, share)) * 100}%` }}
      onKeyDown={(event) => {
        const step = stepOf(event, 100, 1000);
        if (step === 0) return;
        event.preventDefault();
        onMove(time + step);
      }}
    />
  );
}

type Moving = "start" | "end" | "now";

function Timeline({
  recording,
  source,
  part,
  now,
  view,
  onView,
  onMove,
}: {
  recording: string;
  source: ClipSource;
  part: Span;
  now: number;
  view: Span;
  onView: (view: Span) => void;
  onMove: (what: Moving, time: number) => void;
}) {
  const line = useRef<HTMLDivElement>(null);
  const moving = useRef<{ what: Moving; offset: number } | null>(null);
  const duration = source.duration_ms;
  const timeAt = (x: number) => {
    const box = line.current?.getBoundingClientRect();
    if (!box || box.width === 0) return view.start;
    return view.start + ((x - box.left) / box.width) * lengthOf(view);
  };
  // React listens passively, so that the window behind would scroll as well.
  useEffect(() => {
    const element = line.current;
    if (!element) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const box = element.getBoundingClientRect();
      const around = view.start + ((event.clientX - box.left) / box.width) * lengthOf(view);
      const across = event.shiftKey ? event.deltaY || event.deltaX : event.deltaX;
      if (across !== 0) onView(moved(view, (across / box.width) * lengthOf(view), duration));
      else onView(zoomed(view, event.deltaY > 0 ? 1.25 : 0.8, around, duration));
    };
    element.addEventListener("wheel", onWheel, { passive: false });
    return () => element.removeEventListener("wheel", onWheel);
  }, [view, duration, onView]);
  const share = (time: number) => Math.min(1, Math.max(0, shareOf(view, time))) * 100;
  const grip = { view, duration };
  return (
    <div
      ref={line}
      className="clip-line"
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        const name = event.target instanceof HTMLElement ? event.target.className : "";
        const what = name.includes("clip-start") ? "start" : name.includes("clip-end") ? "end" : "now";
        const time = timeAt(event.clientX);
        // A handle stays under the pointer where it was gripped.
        moving.current = { what, offset: what === "now" ? 0 : part[what] - time };
        event.currentTarget.setPointerCapture(event.pointerId);
        if (what === "now") onMove(what, time);
      }}
      onPointerMove={(event) => {
        if (!moving.current) return;
        const { what, offset } = moving.current;
        onMove(what, timeAt(event.clientX) + offset);
      }}
      onLostPointerCapture={() => {
        moving.current = null;
      }}
    >
      <Strip recording={recording} size={source.size} view={view} />
      <div className="clip-rest" style={{ left: 0, width: `${share(part.start)}%` }} />
      <div className="clip-rest" style={{ left: `${share(part.end)}%`, right: 0 }} />
      <div
        className="clip-part"
        style={{ left: `${share(part.start)}%`, width: `${share(part.end) - share(part.start)}%` }}
      />
      <Grip {...grip} label={t("Start of the clip")} className="clip-start" time={part.start} onMove={(t) => onMove("start", t)} />
      <Grip {...grip} label={t("End of the clip")} className="clip-end" time={part.end} onMove={(t) => onMove("end", t)} />
      <Grip {...grip} label={t("Position|time")} className="clip-now" time={now} onMove={(t) => onMove("now", t)} />
    </div>
  );
}

function TimeInput({
  value,
  max,
  onChange,
}: {
  value: number;
  max: number;
  onChange: (time: number) => void;
}) {
  const [text, setText] = useState<string | null>(null);
  const typed = text === null ? value : parseTime(text);
  const wrong = typed === null || typed > max + 10;
  const commit = () => {
    if (text !== null && text !== preciseTime(value) && typed !== null && !wrong) onChange(typed);
  };
  return (
    <TextInput
      className="clip-time"
      value={text ?? preciseTime(value)}
      aria-invalid={wrong ? true : undefined}
      data-tip={wrong ? t("A time up to {max}", { max: preciseTime(max) }) : undefined}
      onChange={setText}
      onBlur={() => {
        commit();
        setText(null);
      }}
      onKeyDown={(event) => {
        const step = { ArrowUp: 100, ArrowDown: -100 }[event.key];
        if (event.key === "Enter") commit();
        else if (event.key === "Escape" && text !== null && text !== preciseTime(value)) {
          // The first press takes back the change, the next one closes the window.
          event.preventDefault();
        } else if (step === undefined) return;
        else {
          event.preventDefault();
          onChange((typed ?? value) + step);
        }
        setText(null);
      }}
    />
  );
}

type Shape = "recorded" | "vertical";
type Tall = "part" | "whole";

function Editor({
  recording,
  name,
  source,
  onClose,
}: {
  recording: string;
  name: string;
  source: ClipSource;
  onClose: () => void;
}) {
  const { duration_ms: duration, size, tracks } = source;
  const [part, setPart] = useState(() => firstPart(duration));
  const [view, setView] = useState<Span>({ start: 0, end: duration });
  const [shape, setShape] = useState<Shape>("recorded");
  const [tall, setTall] = useState<Tall>("part");
  const [position, setPosition] = useState(0.5);
  const [copy, setCopy] = useState(false);
  const [track, setTrack] = useState(tracks.length > 0 ? "0" : NO_SOUND);
  const [busy, setBusy] = useState(false);
  const player = usePlayer(part);
  const vertical = shape === "vertical";
  const copied = copy && !vertical;
  const picture: ClipPicture = vertical
    ? tall === "part"
      ? { type: "vertical_part", position }
      : { type: "vertical_whole" }
    : { type: copy ? "copy" : "original" };

  // A long recording is shown in pieces, and the next one follows by itself.
  const following =
    player.playing && player.now > view.end ? moved(view, player.now - view.start, duration) : view;
  if (following !== view) setView(following);

  const move = (what: Moving, time: number) => {
    let shown = Math.min(duration, Math.max(0, Math.round(time)));
    if (what !== "now") {
      const next = (what === "start" ? withStart : withEnd)(part, time, duration);
      setPart(next);
      shown = next[what];
    }
    player.seek(shown);
    setView(revealed(view, shown, duration));
  };
  const zoom = (factor: number) => {
    const middle = (view.start + view.end) / 2;
    const seen = player.now >= view.start && player.now <= view.end;
    setView(zoomed(view, factor, seen ? player.now : middle, duration));
  };
  const create = async () => {
    setBusy(true);
    const started = await attempt(
      commands.createClip(recording, {
        start_ms: part.start,
        end_ms: part.end,
        picture,
        track: track === NO_SOUND ? null : Number(track),
      }),
    );
    setBusy(false);
    if (started) onClose();
  };
  return (
    <Dialog
      title={t("Create a clip")}
      className="dialog-clip"
      onClose={onClose}
      footer={
        <>
          <p className="dialog-status clip">
            {t("{length} of {name}", { length: preciseTime(lengthOf(part)), name })}
          </p>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button kind="primary" icon={Scissors} disabled={busy} onClick={() => void create()}>
            {t("Create clip")}
          </Button>
        </>
      }
    >
      <Stage
        recording={recording}
        size={size}
        player={player}
        picture={picture}
        onPosition={setPosition}
      />
      <div className="clip-options">
        <Field label={t("Shape")} stacked>
          <Segments<Shape>
            label={t("Shape")}
            value={shape}
            options={[
              { value: "recorded", label: t("As recorded") },
              { value: "vertical", label: t("Vertical") },
            ]}
            onChange={setShape}
          />
        </Field>
        {vertical ? (
          <Field
            label={t("Picture")}
            stacked
            hint={
              tall === "part"
                ? t("Drag the frame to choose what is shown.")
                : t("A blurred copy fills the room above and below.")
            }
          >
            <Segments<Tall>
              label={t("Picture")}
              value={tall}
              options={[
                { value: "part", label: t("Cut out a part") },
                { value: "whole", label: t("Show all") },
              ]}
              onChange={setTall}
            />
          </Field>
        ) : (
          <Toggle
            label={t("Copy without encoding again")}
            hint={t("Ready in a moment, with the same quality and all tracks. The clip can begin some seconds before the start that you choose.")}
            checked={copy}
            onChange={setCopy}
          />
        )}
        {tracks.length > 0 && (
          <Field
            label={t("Sound")}
            stacked
            hint={
              track !== "0" && track !== NO_SOUND && !copied && !player.broken
                ? t("This window always plays the first track.")
                : undefined
            }
          >
            <Select
              value={copied ? "all" : track}
              disabled={copied}
              options={
                copied
                  ? [{ value: "all", label: t("All tracks") }]
                  : [
                      ...tracks.map((track, i) => ({
                        value: String(i),
                        label: track || t("Track {number}", { number: i + 1 }),
                      })),
                      { value: NO_SOUND, label: t("No sound") },
                    ]
              }
              onChange={setTrack}
            />
          </Field>
        )}
        <p className="field-note">
          {vertical
            ? "MP4, 1080 × 1920"
            : `${copied ? t("The format of the recording") : "MP4"}, ${sizeText(size)}`}
        </p>
        {vertical && lengthOf(part) > SHORTS_LIMIT && (
          <p className="field-note">{t("YouTube shows vertical videos as Shorts up to 3 minutes.")}</p>
        )}
        {player.broken && (
          <p className="field-note">
            {t("This window cannot play the format of the recording. It shows single pictures instead.")}
          </p>
        )}
      </div>
      <div className="clip-cut">
        <div className="clip-bar">
          <IconButton
            icon={player.playing ? Pause : Play}
            label={player.playing ? t("Pause") : t("Play")}
            disabled={player.broken}
            data-autofocus
            onClick={player.toggle}
          />
          <span className="clip-clock">
            {preciseTime(player.now)} / {preciseTime(duration)}
          </span>
          <Button onClick={() => move("start", player.now)}>{t("Start here")}</Button>
          <Button onClick={() => move("end", player.now)}>{t("End here")}</Button>
          <span className="spacer" />
          <IconButton
            icon={ZoomOut}
            label={t("Show more of the recording")}
            disabled={lengthOf(view) >= duration}
            onClick={() => zoom(2)}
          />
          <IconButton
            icon={ZoomIn}
            label={t("Show less of the recording")}
            disabled={lengthOf(view) <= 2000}
            onClick={() => zoom(0.5)}
          />
        </div>
        <Timeline
          recording={recording}
          source={source}
          part={part}
          now={player.now}
          view={view}
          onView={setView}
          onMove={move}
        />
        <div className="clip-times">
          <Field label={t("Start")}>
            <TimeInput value={part.start} max={duration} onChange={(t) => move("start", t)} />
          </Field>
          <Field label={t("End")}>
            <TimeInput value={part.end} max={duration} onChange={(t) => move("end", t)} />
          </Field>
        </div>
      </div>
    </Dialog>
  );
}

/** Makes a new video from a part of a recording, also in the shape of a phone. */
export function ClipDialog({ recording, onClose }: { recording: string; onClose: () => void }) {
  const path = useApp((a) => a.library.entries.find((e) => e.id === recording)?.path ?? "");
  const load = useCallback(() => commands.clipSource(recording), [recording]);
  const { value: source, error } = useLoaded(load);
  const name = fileName(path);
  if (source) return <Editor recording={recording} name={name} source={source} onClose={onClose} />;
  return (
    <Dialog title={t("Create a clip")} className="dialog-small" onClose={onClose}>
      <p>{error ?? t("Opening {name}…", { name })}</p>
    </Dialog>
  );
}
