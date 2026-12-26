//! Installing and switching plugins.

use recadra_core::{Error, Result};
use recadra_plugins::PluginManifest;

use crate::event::{Change, NoticeLevel};
use crate::shell;
use crate::studio::{FileFilter, Studio};

const PLUGIN_FILE: FileFilter = FileFilter {
    name: "Plugin description (plugin.json)",
    extensions: &["json"],
};

impl Studio {
    /// Asks for a plugin and tests it. The user then decides about its permissions.
    pub fn choose_plugin(&self) -> Result<Option<PluginManifest>> {
        let Some(path) = self.host.open_file("Install plugin", PLUGIN_FILE) else {
            return Ok(None);
        };
        let manifest = self.plugins.inspect(&path)?;
        self.state.lock().plugin_choice = Some(path);
        Ok(Some(manifest))
    }

    /// Installs the plugin that was chosen last.
    pub fn install_plugin(&self) -> Result<()> {
        let path = self.state.lock().plugin_choice.take();
        let path = path.ok_or_else(|| Error::state("Choose a plugin first."))?;
        let manifest = self.plugins.install(&path)?;
        self.plugins_changed();
        self.events.tell(
            NoticeLevel::Success,
            format!("{} is installed.", manifest.name),
        );
        Ok(())
    }

    pub fn enable_plugin(&self, plugin: String, enabled: bool) -> Result<()> {
        if enabled
            && !self
                .plugins
                .list()
                .iter()
                .any(|p| p.id == plugin && p.manifest.is_some())
        {
            return Err(Error::not_found("This plugin cannot be used."));
        }
        {
            let mut state = self.state.lock();
            let list = &mut state.settings.enabled_plugins;
            list.retain(|id| *id != plugin);
            if enabled {
                list.push(plugin);
            }
            self.plugins.set_enabled(&state.settings.enabled_plugins);
            state.touch(|u| u.settings = true);
        }
        self.plugins_changed();
        Ok(())
    }

    pub fn remove_plugin(&self, plugin: String) -> Result<()> {
        self.plugins.remove(&plugin)?;
        {
            let mut state = self.state.lock();
            state.settings.enabled_plugins.retain(|id| *id != plugin);
            state.touch(|u| u.settings = true);
        }
        self.plugins_changed();
        Ok(())
    }

    /// Looks for plugins that were copied into the folder.
    pub fn rescan_plugins(&self) -> Result<()> {
        self.plugins.rescan();
        self.plugins_changed();
        Ok(())
    }

    pub fn open_plugins_folder(&self) -> Result<()> {
        shell::open_folder(&self.store.paths().plugins_dir())
    }

    fn plugins_changed(&self) {
        self.engine.reload_plugins();
        self.events.send(Change::Plugins(self.plugins.list()));
    }
}
