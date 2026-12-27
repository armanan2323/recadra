import { ChevronDown, ChevronUp, Ellipsis, Plus, TriangleAlert } from "lucide-react";
import { useState } from "react";
import type { Filter } from "../bindings/Filter";
import type { FilterKind } from "../bindings/FilterKind";
import type { PluginFilter } from "../bindings/PluginFilter";
import type { Source } from "../bindings/Source";
import * as commands from "../bindings/commands";
import { type MenuEntry, MenuButton, MenuIconButton } from "../components/Menu";
import { NameInput } from "../components/NameInput";
import { ColorInput, Field, SliderField } from "../components/fields";
import { cx } from "../lib/cx";
import { BUILT_IN, FILTERS, defaultFilter, pluginFilter, usablePlugins } from "../lib/filters";
import { hasAudio, hasVideo } from "../lib/sources";
import { said, t } from "../lib/text";
import { edit } from "../state/actions";
import { app, useApp } from "../state/app";
import { useLive } from "../state/live";
import { useStatus } from "../state/status";

function PluginSettings({
  settings,
  change,
}: {
  settings: PluginFilter;
  change: (settings: PluginFilter) => void;
}) {
  const plugin = useApp((a) => a.plugins.find((p) => p.id === settings.plugin_id));
  if (!plugin?.manifest) {
    return (
      <p className="form-note">
        {t("The plugin {id} is not installed.", { id: settings.plugin_id })}
      </p>
    );
  }
  if (!plugin.enabled) {
    return (
      <p className="form-note">
        {t("{name} is switched off. Turn it on in Settings > Plugins.", { name: plugin.manifest.name })}
      </p>
    );
  }
  return plugin.manifest.params.map((p) => (
    <SliderField
      key={p.id}
      label={p.name}
      unit={p.unit}
      value={settings.params[p.id] ?? p.default}
      min={p.min}
      max={p.max}
      step={p.step > 0 ? p.step : (p.max - p.min) / 200}
      resetTo={p.default}
      onChange={(value) => change({ ...settings, params: { ...settings.params, [p.id]: value } })}
    />
  ));
}

function FilterSettings({ source, filter }: { source: Source; filter: Filter }) {
  const saved = { type: filter.type, settings: filter.settings } as FilterKind;
  const [kind, change] = useLive<FilterKind>(saved, (value) =>
    commands.edit({ type: "update_filter", source: source.id, filter: filter.id, kind: value }),
  );
  if (kind.type === "plugin") {
    return (
      <PluginSettings
        settings={kind.settings}
        change={(settings) => change({ type: "plugin", settings })}
      />
    );
  }
  const defaults = defaultFilter(kind.type).settings as unknown as Record<string, number>;
  const values = kind.settings as unknown as Record<string, number>;
  const set = (key: string, value: number) => {
    const settings = { ...values, [key]: value };
    // A gate that closes above the level where it opens would not make sense.
    if (kind.type === "noise_gate") {
      if (key === "open_db") settings["close_db"] = Math.min(settings["close_db"] ?? value, value);
      if (key === "close_db") settings["open_db"] = Math.max(settings["open_db"] ?? value, value);
    }
    change({ type: kind.type, settings } as unknown as FilterKind);
  };
  return (
    <>
      {kind.type === "chroma_key" && (
        <Field label={t("Color to remove")}>
          <ColorInput
            label={t("Color to remove")}
            value={kind.settings.color}
            onChange={(color) =>
              change({ type: "chroma_key", settings: { ...kind.settings, color } })
            }
          />
        </Field>
      )}
      {FILTERS[kind.type].params.map((p) => (
        <SliderField
          key={p.key}
          label={t(p.label)}
          unit={p.unit}
          factor={p.factor}
          value={values[p.key] ?? 0}
          min={p.min}
          max={p.max}
          step={p.step}
          resetTo={defaults[p.key]}
          onChange={(value) => set(p.key, value)}
        />
      ))}
    </>
  );
}

/** Filters that can be added to a source. */
function addMenu(source: Source): MenuEntry[] {
  const add = (kind: FilterKind) => () => void edit({ type: "add_filter", source: source.id, kind });
  const fits = BUILT_IN.filter((type) =>
    FILTERS[type].target === "video" ? hasVideo(source) : hasAudio(source),
  );
  const plugins = hasAudio(source) ? usablePlugins(app().plugins) : [];
  return [
    ...fits.map((type) => ({ label: t(FILTERS[type].label), run: add(defaultFilter(type)) })),
    ...(plugins.length > 0 ? (["line"] as const) : []),
    ...plugins.map((p) => ({ label: p.manifest?.name ?? p.id, run: add(pluginFilter(p)) })),
  ];
}

export function FiltersForm({ source }: { source: Source }) {
  const [closed, setClosed] = useState<string[]>([]);
  const [renaming, setRenaming] = useState<string | null>(null);
  const problems = useStatus(
    (s) => s?.engine.audio.find((a) => a.source === source.id)?.filter_problems,
  );
  const { filters } = source;
  const label = (filter: Filter) =>
    t(filter.type === "plugin" ? "An audio filter from a plugin." : FILTERS[filter.type].description);
  return (
    <>
      <div className="button-row">
        <MenuButton icon={Plus} menuLabel={t("Add filter")} entries={() => addMenu(source)}>
          {t("Add filter")}
        </MenuButton>
      </div>
      {filters.length === 0 && (
        <p className="form-note">
          {hasAudio(source) && !hasVideo(source)
            ? t("Filters change the sound of this source everywhere it is used. They work from top to bottom.")
            : t("Filters change the picture of this source everywhere it is used. They work from top to bottom.")}
        </p>
      )}
      <ul className="filters">
        {filters.map((filter, index) => {
          const open = !closed.includes(filter.id);
          const reason = problems?.find(([id]) => id === filter.id)?.[1];
          const problem = reason && said(reason);
          const move = (to: "up" | "down") =>
            void edit({ type: "move_filter", source: source.id, filter: filter.id, to });
          return (
            <li key={filter.id} className={cx("filter", !filter.enabled && "filter-off")}>
              <div className="filter-head">
                <input
                  type="checkbox"
                  role="switch"
                  aria-label={t("Use {name}", { name: filter.name })}
                  checked={filter.enabled}
                  onChange={(e) =>
                    void edit({
                      type: "set_filter_enabled",
                      source: source.id,
                      filter: filter.id,
                      enabled: e.target.checked,
                    })
                  }
                />
                {renaming === filter.id ? (
                  <NameInput
                    value={filter.name}
                    label={t("Name of the filter")}
                    onDone={(name) => {
                      setRenaming(null);
                      if (name)
                        void edit({ type: "rename_filter", source: source.id, filter: filter.id, name });
                    }}
                  />
                ) : (
                  <button
                    type="button"
                    className="filter-name"
                    aria-expanded={open}
                    onClick={() =>
                      setClosed(open ? [...closed, filter.id] : closed.filter((id) => id !== filter.id))
                    }
                  >
                    <span className="clip">{filter.name}</span>
                    {open ? <ChevronUp size={14} aria-hidden /> : <ChevronDown size={14} aria-hidden />}
                  </button>
                )}
                {problem && (
                  <span className="row-problem" role="img" aria-label={problem} data-tip={problem}>
                    <TriangleAlert size={14} aria-hidden />
                  </span>
                )}
                <MenuIconButton
                  icon={Ellipsis}
                  label={t("More for {name}", { name: filter.name })}
                  menuLabel={filter.name}
                  align="end"
                  entries={() => [
                    { label: t("Move up"), disabled: index === 0, run: () => move("up") },
                    {
                      label: t("Move down"),
                      disabled: index === filters.length - 1,
                      run: () => move("down"),
                    },
                    { label: t("Rename"), run: () => setRenaming(filter.id) },
                    ...(filter.type === "plugin"
                      ? []
                      : [
                          {
                            label: t("Reset"),
                            run: () =>
                              void edit({
                                type: "update_filter",
                                source: source.id,
                                filter: filter.id,
                                kind: defaultFilter(filter.type),
                              }),
                          },
                        ]),
                    "line",
                    {
                      label: t("Remove"),
                      danger: true,
                      run: () =>
                        void edit({ type: "remove_filter", source: source.id, filter: filter.id }),
                    },
                  ]}
                />
              </div>
              {open && (
                <div className="filter-body">
                  <p className="form-note">{label(filter)}</p>
                  <FilterSettings source={source} filter={filter} />
                </div>
              )}
            </li>
          );
        })}
      </ul>
    </>
  );
}

