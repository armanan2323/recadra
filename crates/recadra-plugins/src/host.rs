//! Installed plugins.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::RwLock;
use recadra_audio::{PluginFactory, Processor};
use recadra_core::{Context, Error, ErrorKind, Result};
use recadra_scenes::filter::PluginFilter;
use serde::Serialize;
use ts_rs::TS;
use wasmi::{Engine, Module};

use crate::manifest::{FILE_NAME, PluginManifest};
use crate::sandbox::{self, Instance, PluginStage, Problems};

const MAX_MODULE_BYTES: u64 = 8 << 20;

#[derive(Clone)]
struct Installed {
    manifest: Arc<PluginManifest>,
    module: Arc<Module>,
}

/// An installed plugin for the user interface.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PluginInfo {
    /// Id of the plugin, or the name of its folder when it cannot be read.
    pub id: String,
    pub manifest: Option<PluginManifest>,
    pub enabled: bool,
    /// Why the plugin does not work.
    pub problem: Option<String>,
}

#[derive(Default)]
struct State {
    /// By folder name, which is the plugin id.
    plugins: BTreeMap<String, Result<Installed>>,
    enabled: Vec<String>,
}

pub struct PluginHost {
    folder: PathBuf,
    engine: Engine,
    state: RwLock<State>,
    problems: Problems,
}

impl PluginHost {
    /// Reads all plugins below `folder`. Only those in `enabled` can be used.
    pub fn open(folder: &Path, enabled: &[String]) -> Arc<Self> {
        let host = Self {
            folder: folder.to_owned(),
            engine: sandbox::engine(),
            state: RwLock::new(State {
                enabled: enabled.to_vec(),
                ..State::default()
            }),
            problems: Problems::default(),
        };
        host.rescan();
        Arc::new(host)
    }

    /// Looks for added and removed plugins.
    pub fn rescan(&self) {
        let mut plugins = BTreeMap::new();
        let folders = std::fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten();
        for entry in folders.filter(|e| e.path().join(FILE_NAME).is_file()) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let loaded = self.load(&entry.path().join(FILE_NAME)).and_then(|plugin| {
                if plugin.manifest.id == name {
                    Ok(plugin)
                } else {
                    Err(Error::invalid(format!(
                        "The folder must be named {} like the plugin.",
                        plugin.manifest.id
                    )))
                }
            });
            if let Err(e) = &loaded {
                tracing::warn!(plugin = name, error = %e.log_line(), "plugin cannot be used");
            }
            plugins.insert(name, loaded);
        }
        self.state.write().plugins = plugins;
    }

    fn load(&self, manifest_path: &Path) -> Result<Installed> {
        let manifest = PluginManifest::read(manifest_path)?;
        let path = manifest_path.with_file_name(&manifest.module);
        let what = "The module of the plugin could not be read.";
        if std::fs::metadata(&path).context(what)?.len() > MAX_MODULE_BYTES {
            return Err(Error::invalid(
                "The module of the plugin is larger than 8 MB.",
            ));
        }
        let bytes = std::fs::read(&path).context(what)?;
        let module = Module::new(&self.engine, &bytes[..]).map_err(|e| {
            Error::new(
                ErrorKind::Backend,
                "The module of the plugin is not valid WebAssembly.",
            )
            .with_detail(e.to_string())
        })?;
        Ok(Installed {
            manifest: Arc::new(manifest),
            module: Arc::new(module),
        })
    }

    pub fn list(&self) -> Vec<PluginInfo> {
        let state = self.state.read();
        let problems = self.problems.lock();
        state
            .plugins
            .iter()
            .map(|(id, plugin)| PluginInfo {
                id: id.clone(),
                manifest: plugin.as_ref().ok().map(|p| (*p.manifest).clone()),
                enabled: state.enabled.contains(id),
                problem: match plugin {
                    Ok(_) => problems.get(id).cloned(),
                    Err(e) => Some(match &e.detail {
                        Some(detail) => format!("{} {detail}", e.message),
                        None => e.message.clone(),
                    }),
                },
            })
            .collect()
    }

    pub fn set_enabled(&self, enabled: &[String]) {
        self.state.write().enabled = enabled.to_vec();
        self.problems.lock().retain(|id, _| enabled.contains(id));
    }

    /// Reads the description of a plugin that is not installed yet.
    pub fn inspect(&self, manifest_path: &Path) -> Result<PluginManifest> {
        Ok((*self.check(manifest_path)?.manifest).clone())
    }

    /// Loads a plugin and lets it process silence once.
    fn check(&self, manifest_path: &Path) -> Result<Installed> {
        if manifest_path
            .file_name()
            .is_none_or(|n| !n.eq_ignore_ascii_case(FILE_NAME))
        {
            return Err(Error::invalid("Choose the file plugin.json of the plugin."));
        }
        let plugin = self.load(manifest_path)?;
        let mut instance = Instance::new(&plugin.module, &plugin.manifest, 2)?;
        instance.set_params(&plugin.manifest, &BTreeMap::new())?;
        instance.process(&mut [
            vec![0.0; recadra_audio::BLOCK],
            vec![0.0; recadra_audio::BLOCK],
        ])?;
        Ok(plugin)
    }

    /// Copies a plugin into the plugin folder. An older version of it is replaced.
    pub fn install(&self, manifest_path: &Path) -> Result<PluginManifest> {
        let plugin = self.check(manifest_path)?;
        let manifest = &plugin.manifest;
        let what = "The plugin could not be copied into the plugin folder.";
        let target = self.folder.join(&manifest.id);
        std::fs::create_dir_all(&target).context(what)?;
        let old = PluginManifest::read(&target.join(FILE_NAME)).ok();
        let source = manifest_path.with_file_name(&manifest.module);
        // The description comes last. Without it the folder is not a plugin.
        if source != target.join(&manifest.module) {
            let _ = std::fs::remove_file(target.join(FILE_NAME));
            std::fs::copy(source, target.join(&manifest.module)).context(what)?;
            std::fs::copy(manifest_path, target.join(FILE_NAME)).context(what)?;
            if let Some(old) = old.filter(|old| old.module != manifest.module) {
                let _ = std::fs::remove_file(target.join(old.module));
            }
        }
        self.problems.lock().remove(&manifest.id);
        tracing::info!(
            plugin = manifest.id,
            version = manifest.version,
            "plugin installed"
        );
        let manifest = (**manifest).clone();
        self.state
            .write()
            .plugins
            .insert(manifest.id.clone(), Ok(plugin));
        Ok(manifest)
    }

    /// Deletes an installed plugin. Files that do not belong to it stay.
    pub fn remove(&self, id: &str) -> Result<()> {
        let mut state = self.state.write();
        // Only names from the list are used, never a path from outside.
        let Some(plugin) = state.plugins.get(id) else {
            return Err(Error::not_found("This plugin is not installed."));
        };
        let folder = self.folder.join(id);
        let what = "The plugin could not be removed.";
        std::fs::remove_file(folder.join(FILE_NAME)).context(what)?;
        if let Ok(plugin) = plugin {
            std::fs::remove_file(folder.join(&plugin.manifest.module)).context(what)?;
        }
        // Fails when the folder contains other files, which must not be lost.
        let _ = std::fs::remove_dir(&folder);
        state.plugins.remove(id);
        state.enabled.retain(|e| e != id);
        self.problems.lock().remove(id);
        Ok(())
    }

    fn create(&self, filter: &PluginFilter, channels: usize) -> Result<Box<dyn Processor>> {
        let plugin = {
            let state = self.state.read();
            let plugin = state.plugins.get(&filter.plugin_id).ok_or_else(|| {
                Error::not_found(format!("The plugin {} is not installed.", filter.plugin_id))
            })?;
            let plugin = plugin.clone()?;
            if !state.enabled.contains(&filter.plugin_id) {
                return Err(Error::state(format!(
                    "The plugin {} is switched off. Switch it on in Settings under Plugins.",
                    plugin.manifest.name
                )));
            }
            plugin
        };
        let id = &plugin.manifest.id;
        let started = Instance::new(&plugin.module, &plugin.manifest, channels)
            .and_then(|mut i| i.set_params(&plugin.manifest, &filter.params).map(|()| i));
        match started {
            Ok(instance) => {
                self.problems.lock().remove(id);
                Ok(Box::new(PluginStage {
                    manifest: plugin.manifest,
                    instance: Some(instance),
                    problems: self.problems.clone(),
                }))
            }
            Err(e) => {
                let reason = e.detail.as_deref().unwrap_or("");
                self.problems
                    .lock()
                    .insert(id.clone(), format!("{} {reason}", e.message));
                Err(e)
            }
        }
    }

    /// Creates filters for the audio mixer.
    pub fn factory(self: &Arc<Self>) -> Arc<PluginFactory> {
        let host = self.clone();
        Arc::new(move |filter, channels| host.create(filter, channels))
    }
}
