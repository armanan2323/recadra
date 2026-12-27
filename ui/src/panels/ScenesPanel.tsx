import { Ellipsis, Plus } from "lucide-react";
import * as commands from "../bindings/commands";
import { IconButton } from "../components/Button";
import { MenuIconButton, openContextMenu } from "../components/Menu";
import { NameInput } from "../components/NameInput";
import { SortableList } from "../components/SortableList";
import { sceneMenu } from "../lib/menus";
import { t } from "../lib/text";
import { addScene, currentScene, edit, removeScene } from "../state/actions";
import { app, useApp } from "../state/app";
import { attempt } from "../state/notices";
import { select, useView } from "../state/view";

export function ScenesPanel() {
  const collection = useApp((a) => a.scenes.collection);
  const renaming = useView((v) => v.renaming);
  const rename = (id: string | null) => useView.setState({ renaming: id });
  const { scenes, current_scene: current } = collection;
  return (
    <section className="panel" aria-label={t("Scenes")}>
      <header className="panel-head">
        <h2>{t("Scenes")}</h2>
        <IconButton icon={Plus} label={t("Add scene")} onClick={() => void addScene()} />
        <MenuIconButton
          icon={Ellipsis}
          label={t("More for this scene")}
          menuLabel={t("Scene")}
          align="end"
          entries={() => {
            const scene = currentScene();
            return scene ? sceneMenu(scene) : [];
          }}
        />
      </header>
      <SortableList
        label={t("Scenes")}
        items={scenes}
        selected={current}
        onMove={(scene, index) =>
          void edit({ type: "move_scene", scene: scene.id, to: { index } })
        }
        onMenu={(event, scene) => openContextMenu(event, scene.name, sceneMenu(scene))}
        onKey={(event, scene) => {
          if (event.key === "F2") rename(scene.id);
          else if (event.key === "Delete" && app().scenes.collection.scenes.length > 1) {
            void removeScene(scene);
          } else return;
          event.preventDefault();
          event.stopPropagation();
        }}
      >
        {(scene, { selected, main }) =>
          renaming === scene.id ? (
            <NameInput
              value={scene.name}
              label={t("Name of the scene")}
              onDone={(name) => {
                rename(null);
                if (name) void edit({ type: "rename_scene", scene: scene.id, name });
              }}
            />
          ) : (
            <button
              type="button"
              role="gridcell"
              className="row-main"
              aria-current={selected}
              {...main}
              onClick={() => {
                if (selected) return;
                select(null);
                void attempt(commands.switchScene(scene.id));
              }}
              onDoubleClick={() => rename(scene.id)}
            >
              <span className="clip">{scene.name}</span>
            </button>
          )
        }
      </SortableList>
    </section>
  );
}
