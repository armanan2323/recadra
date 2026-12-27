/** Building blocks of the settings pages, which hide themselves during a search. */
import { type ReactNode, createContext, useContext } from "react";
import type { Size } from "../bindings/Size";
import type { VideoCodec } from "../bindings/VideoCodec";
import type { VideoEncoderSettings } from "../bindings/VideoEncoderSettings";
import type { RateControl } from "../bindings/RateControl";
import {
  Field,
  type FieldProps,
  NumberInput,
  Select,
  Toggle,
  type ToggleProps,
} from "../components/fields";
import { type Pictures, VIDEO_CODECS, available } from "../lib/encoding";
import { size as sizeText } from "../lib/format";
import { type Plain, said, searchWords, t } from "../lib/text";
import { useApp } from "../state/app";

/** The search text in lower case. Empty while nobody searches. */
export const SearchContext = createContext("");

/** Nobody has to know where a word is written with ё. */
const plain = (text: string) => text.toLowerCase().replaceAll("ё", "е");

/** Whether all searched words appear in some text. */
export function matches(search: string, text: string): boolean {
  const found = plain(text);
  return plain(search).split(/\s+/).every((word) => found.includes(word));
}

/** Anything that can be found by the words that describe it. */
export function Found({ words, children }: { words: string; children: ReactNode }) {
  const search = useContext(SearchContext);
  if (search && !matches(search, searchWords(words))) return null;
  return <div className="setting">{children}</div>;
}

const textOf = (node: ReactNode) => (typeof node === "string" ? node : "");

/** Further words under which a setting can be found. */
interface Words {
  words?: string;
}

export function SettingField({ words = "", ...field }: FieldProps & Words) {
  return (
    <Found words={`${field.label} ${textOf(field.hint)} ${words}`}>
      <Field {...field} />
    </Found>
  );
}

export function SettingToggle({ words = "", ...toggle }: ToggleProps & Words) {
  return (
    <Found words={`${toggle.label} ${textOf(toggle.hint)} ${words}`}>
      <Toggle {...toggle} />
    </Found>
  );
}

/** A part of a page. It disappears when the search finds nothing in it. */
export function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="settings-group" aria-label={title}>
      <h4>{title}</h4>
      {children}
    </section>
  );
}

const SIZES: Size[] = [
  [3840, 2160],
  [2560, 1440],
  [1920, 1080],
  [1600, 900],
  [1280, 720],
  [852, 480],
  [1080, 1920],
  [720, 1280],
].map(([width = 0, height = 0]) => ({ width, height }));

const sizeKey = (s: Size) => `${s.width}x${s.height}`;

/** A common picture size or any other one. */
export function SizeChoice({
  value,
  onChange,
  inherit,
}: {
  value: Size | null;
  onChange: (size: Size | null) => void;
  /** Offers to use another setting instead of an own size. */
  inherit?: { label: string; size: Size };
}) {
  const known = value !== null && SIZES.some((s) => sizeKey(s) === sizeKey(value));
  const shown = value === null ? "inherit" : known ? sizeKey(value) : "custom";
  return (
    <span className="stack">
      <Select
        value={shown}
        options={[
          ...(inherit ? [{ value: "inherit", label: `${inherit.label} (${sizeText(inherit.size)})` }] : []),
          ...SIZES.map((s) => ({ value: sizeKey(s), label: sizeText(s) })),
          { value: "custom", label: t("Another size") },
        ]}
        onChange={(key) => {
          if (key === "inherit") onChange(null);
          else if (key === "custom") {
            // One step away from a common size, so that the fields appear.
            const from = value ?? inherit?.size ?? { width: 1920, height: 1080 };
            onChange({ ...from, width: from.width - 2 });
          } else onChange(SIZES.find((s) => sizeKey(s) === key) ?? null);
        }}
      />
      {shown === "custom" && value && (
        <span className="pair">
          <NumberInput
            label={t("Width")}
            value={value.width}
            onChange={(width) => onChange({ ...value, width: even(width) })}
            min={32}
            max={8192}
            step={2}
          />
          <span aria-hidden>×</span>
          <NumberInput
            label={t("Height")}
            value={value.height}
            onChange={(height) => onChange({ ...value, height: even(height) })}
            min={32}
            max={8192}
            step={2}
          />
        </span>
      )}
    </span>
  );
}

/** Video encoders only accept even sizes. */
const even = (n: number) => Math.round(n / 2) * 2;

const MODES: Record<RateControl["mode"], Plain> = {
  quality: "Constant quality",
  cbr: "Constant bit rate",
  vbr: "Variable bit rate",
};

function rateFor(mode: RateControl["mode"], current: RateControl): RateControl {
  const kbps = current.mode === "quality" ? 12_000 : current.kbps;
  switch (mode) {
    case "quality":
      return { mode, level: 22 };
    case "cbr":
      return { mode, kbps };
    case "vbr":
      return { mode, kbps, max_kbps: Math.round(kbps * 1.5) };
  }
}

/** Codec, encoder and quality for recordings or streams. */
export function EncoderFields({
  value,
  onChange,
  pictures,
  codecs = Object.keys(VIDEO_CODECS) as VideoCodec[],
  streaming = false,
}: {
  value: VideoEncoderSettings;
  onChange: (change: Partial<VideoEncoderSettings>) => void;
  pictures: Pictures;
  /** Formats that can be chosen. */
  codecs?: VideoCodec[];
  streaming?: boolean;
}) {
  const overview = useApp((a) => a.encoders);
  const usable = available(overview, value.codec, pictures);
  const all = overview.reports.filter((r) => r.codec === value.codec);
  const used = value.encoder === null ? usable[0] : all.find((r) => r.id === value.encoder);
  const rate = value.rate_control;
  const works = (codec: VideoCodec) =>
    overview.testing || available(overview, codec, pictures).length > 0;
  const broken = used && used.state !== "available";
  return (
    <>
      <SettingField
        label={t("Video format")}
        words="codec h264 hevc h265 av1"
        hint={
          streaming && value.codec !== "h264"
            ? t("Not every streaming service accepts this format. H.264 works everywhere.")
            : undefined
        }
      >
        <Select
          value={value.codec}
          options={codecs.map((codec) => ({
            value: codec,
            label: works(codec) ? VIDEO_CODECS[codec] : t("{format} (no working encoder)", { format: VIDEO_CODECS[codec] }),
          }))}
          onChange={(codec) => onChange({ codec, encoder: null })}
        />
      </SettingField>
      <SettingField
        label={t("Encoder")}
        words="nvenc nvidia intel quick sync amd amf hardware software graphics card"
        error={
          broken
            ? used.state === "failed"
              ? t("{name} does not work here. {reason}", { name: said(used.name), reason: said(used.reason) })
              : t("{name} is not part of the installed FFmpeg.", { name: said(used.name) })
            : null
        }
        hint={
          usable.length === 0 && !overview.testing
            ? t("There is no working encoder for this format on this computer.")
            : t("Only encoders that passed a test on this computer can be chosen. Automatic prefers the graphics card that composes the picture.")
        }
      >
        <Select
          value={value.encoder ?? ""}
          options={[
            {
              value: "",
              label: usable[0] ? t("Automatic ({name})", { name: said(usable[0].name) }) : t("Automatic"),
            },
            ...all.map((r) => ({
              value: r.id,
              label:
                r.state === "available" ? said(r.name) : t("{name} (not available)", { name: said(r.name) }),
              disabled: r.state !== "available",
            })),
          ]}
          onChange={(id) => onChange({ encoder: id === "" ? null : id })}
        />
      </SettingField>
      <SettingField
        label={t("Preset")}
        words="speed performance quality"
        hint={used && !used.has_presets ? t("This encoder has no presets.") : undefined}
      >
        <Select
          value={value.preset}
          disabled={used !== undefined && !used.has_presets}
          options={[
            { value: "performance", label: t("Fast, for the least load") },
            { value: "balanced", label: t("Balanced") },
            { value: "quality", label: t("Best quality") },
          ]}
          onChange={(preset) => onChange({ preset })}
        />
      </SettingField>
      <SettingField
        label={t("Rate control")}
        words="bitrate cbr vbr cq crf quality"
        hint={
          streaming ? t("Most streaming services ask for a constant bit rate.") : undefined
        }
      >
        <Select
          value={rate.mode}
          options={(Object.keys(MODES) as RateControl["mode"][])
            .filter((mode) => !streaming || mode !== "quality" || rate.mode === "quality")
            .map((mode) => ({ value: mode, label: t(MODES[mode]) }))}
          onChange={(mode) => onChange({ rate_control: rateFor(mode, rate) })}
        />
      </SettingField>
      {rate.mode === "quality" ? (
        <SettingField
          label={t("Quality level")}
          words="cq crf"
          hint={t("From 0 to 51. Lower levels look better and need more space. 18 to 24 suits most recordings.")}
        >
          <NumberInput
            value={rate.level}
            onChange={(level) => onChange({ rate_control: { mode: "quality", level } })}
            min={0}
            max={51}
          />
        </SettingField>
      ) : (
        <SettingField label={rate.mode === "vbr" ? t("Average bit rate") : t("Bit rate")} words="kbps video">
          <NumberInput
            value={rate.kbps}
            onChange={(kbps) =>
              onChange({
                rate_control:
                  rate.mode === "vbr"
                    ? { mode: "vbr", kbps, max_kbps: Math.max(kbps, rate.max_kbps) }
                    : { mode: "cbr", kbps },
              })
            }
            min={100}
            max={500_000}
            step={500}
            unit="kbit/s"
          />
        </SettingField>
      )}
      {rate.mode === "vbr" && (
        <SettingField label={t("Highest bit rate")} words="maximum kbps video">
          <NumberInput
            value={rate.max_kbps}
            onChange={(max_kbps) =>
              onChange({
                rate_control: { mode: "vbr", kbps: Math.min(rate.kbps, max_kbps), max_kbps },
              })
            }
            min={100}
            max={500_000}
            step={500}
            unit="kbit/s"
          />
        </SettingField>
      )}
      <SettingField
        label={t("Keyframe interval")}
        words="gop"
        hint={streaming ? t("Most streaming services ask for 2 seconds.") : undefined}
      >
        <NumberInput
          value={value.keyframe_interval_s}
          onChange={(keyframe_interval_s) => onChange({ keyframe_interval_s })}
          min={1}
          max={20}
          unit="s"
        />
      </SettingField>
    </>
  );
}
