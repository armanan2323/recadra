import { Ellipsis, Eye, EyeOff, Lock, LockOpen, Plus, TriangleAlert } from "lucide-react";
import type { Source } from "../bindings/Source";
import { Button, IconButton } from "../components/Button";
import { MenuIconButton, openContextMenu } from "../components/Menu";
import { NameInput } from "../components/NameInput";
import { SortableList } from "../components/SortableList";
import { cx } from "../lib/cx";
import { itemMenu } from "../lib/menus";
import { SOURCE_TYPES } from "../lib/sources";
import { said, t } from "../lib/text";
import { edit, removeItem } from "../state/actions";
import { useApp } from "../state/app";
import { sourceStatus, useStatus } from "../state/status";
import { inspect, openDialog, select, selected as findSelection, useView } from "../state/view";

/** A warning next to sources that show nothing. */
export function SourceProblem({ source }: { source: string }) {
  const reason = useStatus((s) => {
    const status = sourceStatus(s, source);
    return status?.state === "waiting" || status?.state === "failed" ? status.reason : null;
  });
  if (!reason) return null;
  const problem = said(reason);
  return (
    <span className="row-problem" role="img" aria-label={problem} data-tip={problem}>
      <TriangleAlert size={14} aria-hidden />
    </span>
  );
}

export function SourcesPanel() {
  const collection = useApp((a) => a.scenes.collection);
  const selection = useView((v) => v.selection);
  const renaming = useView((v) => v.renaming);
  const scene = collection.scenes.find((s) => s.id === collection.current_scene);
  const items = scene?.items ?? [];
  const sourceOf = (id: string): Source | undefined => collection.sources.find((s) => s.id === id);
  const add = () => openDialog({ type: "add_source" });
  return (
    <section className="panel" aria-label={t("Sources")}>
      <header className="panel-head">
        <h2>{t("Sources")}</h2>
        <IconButton icon={Plus} label={t("Add source")} onClick={add} />
        <MenuIconButton
          icon={Ellipsis}
          label={t("More for this source")}
          menuLabel={t("Source")}
          align="end"
          disabled={!items.some((i) => i.id === selection?.item)}
          entries={() => {
            const target = findSelection();
            return target?.item ? itemMenu(target.item, target.source) : [];
          }}
        />
      </header>
      {items.length === 0 ? (
        <div className="empty">
          <p>
            {t("This scene is empty. Add a display, window or camera to see it in the preview, or drop pictures and videos on this window.")}
          </p>
          <Button kind="primary" icon={Plus} onClick={add}>
            {t("Add source")}
          </Button>
        </div>
      ) : (
        <SortableList
          label={t("Sources, from front to back")}
          items={items}
          selected={selection?.item ?? null}
          onMove={(item, index) =>
            void edit({
              type: "move_item",
              scene: collection.current_scene,
              item: item.id,
              to: { index },
            })
          }
          onMenu={(event, item) => {
            const source = sourceOf(item.source_id);
            if (!source) return;
            select({ source: source.id, item: item.id });
            openContextMenu(event, source.name, itemMenu(item, source));
          }}
          onKey={(event, item) => {
            const source = sourceOf(item.source_id);
            if (event.key === "F2") useView.setState({ renaming: item.id });
            else if (event.key === "Delete" && source) void removeItem(item, source);
            else return;
            event.preventDefault();
            event.stopPropagation();
          }}
        >
          {(item, { selected, main }) => {
            const source = sourceOf(item.source_id);
            if (!source) return null;
            const { icon: Icon, label } = SOURCE_TYPES[source.type];
            const target = { source: source.id, item: item.id };
            const set = (change: { visible: boolean } | { locked: boolean }) =>
              void edit({
                ...("visible" in change
                  ? { type: "set_visible", visible: change.visible }
                  : { type: "set_locked", locked: change.locked }),
                scene: collection.current_scene,
                item: item.id,
              });
            if (renaming === item.id) {
              return (
                <NameInput
                  value={source.name}
                  label={t("Name of the source")}
                  onDone={(name) => {
                    useView.setState({ renaming: null });
                    if (name) void edit({ type: "rename_source", source: source.id, name });
                  }}
                />
              );
            }
            return (
              <>
                <button
                  type="button"
                  role="gridcell"
                  className={cx("row-main", !item.visible && "row-hidden")}
                  aria-label={[source.name, t(label), !item.visible && t("hidden")].filter(Boolean).join(", ")}
                  aria-pressed={selected}
                  {...main}
                  onClick={() => select(target)}
                  onDoubleClick={() => inspect(target)}
                >
                  <Icon size={15} aria-hidden />
                  <span className="clip">{source.name}</span>
                </button>
                <SourceProblem source={source.id} />
                <IconButton
                  icon={item.locked ? Lock : LockOpen}
                  label={item.locked ? t("Unlock position") : t("Lock position")}
                  size={14}
                  tabIndex={-1}
                  className={cx("row-action", !item.locked && "row-action-idle")}
                  onClick={() => set({ locked: !item.locked })}
                />
                <IconButton
                  icon={item.visible ? Eye : EyeOff}
                  label={item.visible ? t("Hide") : t("Show")}
                  size={14}
                  tabIndex={-1}
                  className="row-action"
                  onClick={() => set({ visible: !item.visible })}
                />
              </>
            );
          }}
        </SortableList>
      )}
    </section>
  );
}
