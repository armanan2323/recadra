//! Locations of application data.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use recadra_core::{APP_ID, Context, Error, FORMER_ID, Result};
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
    /// Where settings were until version 0.2.0, when the program had another name.
    pub former: Option<PathBuf>,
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
    /// 1. `RECADRA_DATA_DIR`, used by tests and automation.
    /// 2. A `portable-data` folder next to the program, created on demand when a
    ///    file named `portable.txt` exists there.
    /// 3. The user's application data folders.
    pub fn detect() -> Result<Self> {
        if let Some(dir) = std::env::var_os("RECADRA_DATA_DIR").filter(|d| !d.is_empty()) {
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
        let roaming = known_folder(&FOLDERID_RoamingAppData)?;
        Ok(Self {
            config: roaming.join(APP_ID),
            local: known_folder(&FOLDERID_LocalAppData)?.join(APP_ID),
            portable: false,
            former: Some(roaming.join(FORMER_ID)),
        })
    }

    /// Keeps everything below one folder.
    pub fn in_folder(dir: &Path) -> Self {
        Self {
            config: dir.join("config"),
            local: dir.join("local"),
            portable: true,
            former: None,
        }
    }

    /// Copies settings, profiles, scenes and plugins from the former folder, unless this
    /// program has data of its own. Returns whether it did.
    pub fn take_over(&self) -> Result<bool> {
        let Some(former) = &self.former else {
            return Ok(false);
        };
        // This file has content only while the copy is made.
        let mark = self.config.join("copying");
        let interrupted = fs::read(&mark).is_ok_and(|text| !text.is_empty());
        let own = self.settings_file().exists() || self.profiles_dir().exists();
        if own && !interrupted || !former.join("settings.json").is_file() {
            return Ok(false);
        }
        fs::create_dir_all(&self.config)?;
        let mut file = File::create(&mark)?;
        file.write_all(b"not complete")?;
        let copied = copy_folder(former, &self.config);
        // Also after an error, because the user goes on from here, and the next start must not
        // replace that. Another program may hold the file, so its content counts.
        file.set_len(0)?;
        drop(file);
        let _ = fs::remove_file(&mark);
        copied.map(|()| true)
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

/// Copies files and folders, but no links.
fn copy_folder(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (kind, source) = (entry.file_type()?, entry.path());
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_folder(&source, &target)?;
        } else if kind.is_file() {
            fs::copy(&source, &target)?;
        }
    }
    Ok(())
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
        assert!(paths.former.is_none(), "nothing from outside is read");
    }

    /// A folder as the program left it under its former name, and paths that know it.
    fn former() -> (tempfile::TempDir, PathBuf, AppPaths) {
        let dir = tempfile::tempdir().unwrap();
        let former = dir.path().join("former");
        fs::create_dir_all(former.join(r"plugins\example")).unwrap();
        fs::create_dir_all(former.join(r"profiles\backups")).unwrap();
        for file in [
            "settings.json",
            "recordings.json",
            r"profiles\a.json",
            r"profiles\backups\a.json.1",
            r"plugins\example\plugin.json",
        ] {
            fs::write(former.join(file), file).unwrap();
        }
        let mut paths = AppPaths::in_folder(&dir.path().join("own"));
        paths.former = Some(former.clone());
        (dir, former, paths)
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn files_in(folder: &Path) -> Vec<std::ffi::OsString> {
        let entries = fs::read_dir(folder).unwrap();
        entries.map(|e| e.unwrap().file_name()).collect()
    }

    #[test]
    fn data_with_the_former_name_is_copied_once() {
        let (_dir, former, paths) = former();
        assert!(paths.take_over().unwrap());
        for file in [r"profiles\backups\a.json.1", r"plugins\example\plugin.json"] {
            assert_eq!(read(&paths.config.join(file)), file);
        }
        assert!(former.join("settings.json").exists(), "the original stays");

        assert_eq!(files_in(&paths.config), files_in(&former), "nothing else");

        fs::write(paths.settings_file(), "changed").unwrap();
        assert!(!paths.take_over().unwrap());
        assert_eq!(read(&paths.settings_file()), "changed");
    }

    /// `docs/TROUBLESHOOTING.md` recommends to rename the file with the settings.
    #[test]
    fn missing_settings_do_not_bring_old_profiles_back() {
        let (_dir, _, paths) = former();
        assert!(paths.take_over().unwrap());
        let profile = paths.profiles_dir().join("a.json");
        fs::write(&profile, "changed").unwrap();
        fs::remove_file(paths.settings_file()).unwrap();
        assert!(!paths.take_over().unwrap());
        assert_eq!(read(&profile), "changed");
        assert!(!paths.settings_file().exists());
    }

    #[test]
    fn an_interrupted_copy_is_repeated() {
        let (_dir, former, paths) = former();
        fs::create_dir_all(paths.profiles_dir()).unwrap();
        fs::write(paths.settings_file(), "half").unwrap();
        fs::write(paths.config.join("copying"), "not complete").unwrap();
        assert!(paths.take_over().unwrap());
        assert_eq!(read(&paths.settings_file()), "settings.json");
        assert_eq!(
            files_in(&paths.config),
            files_in(&former),
            "the mark is gone"
        );
    }

    #[test]
    fn what_comes_after_a_failed_copy_is_not_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_dir, former, paths) = former();
        let locked = former.join(r"profiles\a.json");
        let mut options = fs::OpenOptions::new();
        let locked = options.read(true).share_mode(0).open(locked).unwrap();
        assert!(paths.take_over().is_err());
        drop(locked);
        fs::write(paths.settings_file(), "new").unwrap();
        assert!(!paths.take_over().unwrap());
        assert_eq!(read(&paths.settings_file()), "new");
    }

    #[test]
    fn nothing_is_copied_without_former_settings() {
        let (_dir, former, mut paths) = former();
        fs::remove_file(former.join("settings.json")).unwrap();
        assert!(!paths.take_over().unwrap());
        paths.former = None;
        assert!(!paths.take_over().unwrap());
        assert!(!paths.config.exists());
    }

    #[test]
    fn an_installed_program_knows_its_former_folder() {
        let paths = AppPaths::detect().unwrap();
        assert_eq!(paths.former.unwrap().file_name().unwrap(), FORMER_ID);
    }
}
