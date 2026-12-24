//! Locations of application data.

use std::path::{Path, PathBuf};

use rift_core::{APP_ID, Context, Error, Result};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_RoamingAppData, FOLDERID_Videos, KF_FLAG_DEFAULT,
    SHGetKnownFolderPath,
};
use windows::core::GUID;

/// Folders used by the application.
#[derive(Debug, Clone)]
pub struct AppPaths {
    /// Settings, profiles and scene collections.
    pub config: PathBuf,
    /// Logs, caches and other data that can be recreated.
    pub local: PathBuf,
    /// True when all data is kept next to the program.
    pub portable: bool,
}

fn known_folder(id: &GUID) -> Result<PathBuf> {
    // SAFETY: the call returns a terminated string that must be freed with
    // CoTaskMemFree, also when it fails (null is accepted).
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)
            .context("A Windows user folder could not be found.")?;
        let path = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        path.map(PathBuf::from)
            .map_err(|_| Error::internal("A Windows user folder has an invalid name."))
    }
}

impl AppPaths {
    /// Determines the data folders.
    ///
    /// 1. `RIFT_STUDIO_DATA_DIR`, used by tests and automation.
    /// 2. A `portable-data` folder next to the program, created on demand when a
    ///    file named `portable.txt` exists there.
    /// 3. The user's application data folders.
    pub fn detect() -> Result<Self> {
        if let Some(dir) = std::env::var_os("RIFT_STUDIO_DATA_DIR").filter(|d| !d.is_empty()) {
            return Ok(Self::in_folder(Path::new(&dir)));
        }
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf));
        if let Some(dir) = exe_dir
            && dir.join("portable.txt").is_file()
        {
            return Ok(Self::in_folder(&dir.join("portable-data")));
        }
        Ok(Self {
            config: known_folder(&FOLDERID_RoamingAppData)?.join(APP_ID),
            local: known_folder(&FOLDERID_LocalAppData)?.join(APP_ID),
            portable: false,
        })
    }

    /// Keeps everything below one folder.
    pub fn in_folder(dir: &Path) -> Self {
        Self {
            config: dir.join("config"),
            local: dir.join("local"),
            portable: true,
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.json")
    }

    pub fn library_file(&self) -> PathBuf {
        self.config.join("recordings.json")
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.config.join("profiles")
    }

    pub fn collections_dir(&self) -> PathBuf {
        self.config.join("scenes")
    }

    pub fn plugins_dir(&self) -> PathBuf {
        self.config.join("plugins")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.local.join("logs")
    }

    pub fn webview_dir(&self) -> PathBuf {
        self.local.join("webview")
    }

    /// Cookies and cache of the web pages in browser sources. Apart from the web view of the
    /// interface, because pages are not trusted.
    pub fn browser_dir(&self) -> PathBuf {
        self.local.join("browser")
    }

    pub fn encoder_cache_file(&self) -> PathBuf {
        self.local.join("encoders.json")
    }
}

/// The user's Videos folder, where recordings go unless configured otherwise.
pub fn default_recordings_dir() -> Result<PathBuf> {
    known_folder(&FOLDERID_Videos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_folders_exist() {
        assert!(default_recordings_dir().unwrap().is_absolute());
        assert!(known_folder(&FOLDERID_LocalAppData).unwrap().is_dir());
    }

    #[test]
    fn one_folder_mode_keeps_everything_inside() {
        let paths = AppPaths::in_folder(Path::new(r"D:\data"));
        for p in [
            paths.settings_file(),
            paths.logs_dir(),
            paths.plugins_dir(),
            paths.webview_dir(),
            paths.browser_dir(),
        ] {
            assert!(p.starts_with(r"D:\data"));
        }
    }
}
