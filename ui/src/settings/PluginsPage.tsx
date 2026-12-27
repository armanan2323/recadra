import { FolderOpen, Plus, RefreshCw, Trash2 } from "lucide-react";
import { useState } from "react";
import type { PluginInfo } from "../bindings/PluginInfo";
import type { PluginManifest } from "../bindings/PluginManifest";
import type { PluginPermission } from "../bindings/PluginPermission";
import * as commands from "../bindings/commands";
import { Button, IconButton } from "../components/Button";
import { type Plain, rich, said, t } from "../lib/text";
import { useApp } from "../state/app";
import { attempt, showError } from "../state/notices";
import { confirm } from "../state/view";
import { Found } from "./parts";

const PERMISSIONS: Record<PluginPermission, Plain> = {
  log: "Write messages to the log of Recadra",
};

const authorOf = ({ author }: PluginManifest) => author || t("an unknown author");

function Permissions({ manifest }: { manifest: PluginManifest }) {
  return (
    <ul className="permissions">
      <li>{t("Change the sound of sources that you add it to")}</li>
      {manifest.permissions.map((p) => (
        <li key={p}>{t(PERMISSIONS[p])}</li>
      ))}
    </ul>
  );
}

function PluginRow({ plugin }: { plugin: PluginInfo }) {
  const { manifest } = plugin;
  const name = manifest?.name ?? plugin.id;
  return (
    <div className="plugin">
      <input
        type="checkbox"
        role="switch"
        aria-label={t("Use {name}", { name })}
        checked={plugin.enabled}
        disabled={!manifest}
        onChange={(e) => void attempt(commands.enablePlugin(plugin.id, e.target.checked))}
      />
      <div className="plugin-text">
        <p>
          <strong>{name}</strong>
          {manifest && ` ${manifest.version}`}
        </p>
        {manifest && (
          <p className="field-note">
            {manifest.description}{" "}
            {manifest.license
              ? t("By {author}, {license} license.", { author: authorOf(manifest), license: manifest.license })
              : t("By {author}.", { author: authorOf(manifest) })}
          </p>
        )}
        {plugin.problem && <p className="field-note field-error">{said(plugin.problem)}</p>}
      </div>
      <IconButton
        icon={Trash2}
        label={t("Remove {name}", { name })}
        onClick={() =>
          void confirm({
            title: t("Remove {name}?", { name }),
            message: t("The plugin is deleted. Filters that use it stay in your scenes without effect."),
            action: t("Remove plugin"),
            danger: true,
          }).then((yes) => yes && attempt(commands.removePlugin(plugin.id)))
        }
      />
    </div>
  );
}

export function PluginsPage() {
  const plugins = useApp((a) => a.plugins);
  /** Waits for the decision of the user. */
  const [offered, setOffered] = useState<PluginManifest | null>(null);
  const choose = async () => {
    try {
      setOffered(await commands.choosePlugin());
    } catch (error) {
      showError(error);
    }
  };
  return (
    <>
      <Found words="plugins install add">
        <p className="form-note">
          {t("Plugins add audio filters. They run isolated from the rest of the program, without access to files, the network or your screen. Plugins for OBS do not work here.")}
        </p>
        <div className="button-row">
          <Button icon={Plus} onClick={() => void choose()}>
            {t("Install plugin")}
          </Button>
          <Button icon={FolderOpen} onClick={() => void attempt(commands.openPluginsFolder())}>
            {t("Open folder")}
          </Button>
          <Button icon={RefreshCw} onClick={() => void attempt(commands.rescanPlugins())}>
            {t("Look for changes")}
          </Button>
        </div>
      </Found>
      {offered && (
        <div className="offer" role="group" aria-label={t("Install {name}", { name: offered.name })}>
          <p>
            {rich("{name} {version} by {author}", {
              name: <strong>{offered.name}</strong>,
              version: offered.version,
              author: authorOf(offered),
            })}
          </p>
          <p className="field-note">{offered.description}</p>
          <p>{t("This plugin can:")}</p>
          <Permissions manifest={offered} />
          <div className="button-row">
            <Button
              kind="primary"
              onClick={() => {
                setOffered(null);
                void attempt(commands.installPlugin());
              }}
            >
              {t("Install")}
            </Button>
            <Button onClick={() => setOffered(null)}>{t("Do not install")}</Button>
          </div>
        </div>
      )}
      {plugins.length === 0 ? (
        <p className="form-note">{t("No plugins are installed.")}</p>
      ) : (
        plugins.map((plugin) => (
          <Found key={plugin.id} words={`${plugin.manifest?.name ?? ""} ${plugin.id} plugin`}>
            <PluginRow plugin={plugin} />
          </Found>
        ))
      )}
    </>
  );
}
