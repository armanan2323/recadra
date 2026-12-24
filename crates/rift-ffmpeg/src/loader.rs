//! Finds and loads the FFmpeg shared libraries.

use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use libloading::os::windows as winlib;
use parking_lot::Mutex;
use rift_core::{Error, ErrorKind, Result};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ffi::avcodec::AvCodec;
use crate::ffi::avformat::AvFormat;
use crate::ffi::avutil::AvUtil;
use crate::ffi::swresample::SwResample;
use crate::ffi::swscale::SwScale;
use crate::ffi::types;

/// `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS`: resolve
/// dependencies next to the DLL and in the system directory, never in the
/// current directory.
const LOAD_FLAGS: u32 = 0x0000_0100 | 0x0000_1000;

/// The loaded FFmpeg libraries. Never unloaded once available.
pub struct Ffmpeg {
    pub(crate) util: AvUtil,
    pub(crate) codec: AvCodec,
    pub(crate) format: AvFormat,
    pub(crate) scale: SwScale,
    pub(crate) resample: SwResample,
    info: FfmpegInfo,
}

/// Facts about the loaded FFmpeg build, for the UI and diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FfmpegInfo {
    pub version: String,
    pub license: String,
    /// True when the build is covered by the GPL. Such a build may be used
    /// locally but must not be redistributed with Rift Studio.
    pub gpl: bool,
    pub directory: String,
    pub configuration: String,
}

/// Where to look for FFmpeg, in addition to the built-in locations.
#[derive(Debug, Clone, Default)]
pub struct SearchPaths {
    /// Directory chosen by the user in the settings. Checked first.
    pub custom: Option<PathBuf>,
    /// Whether directories on `PATH` may be used as a last resort.
    pub allow_path: bool,
}

static INSTANCE: OnceLock<Ffmpeg> = OnceLock::new();
static LOAD_LOCK: Mutex<()> = Mutex::new(());

fn library_names() -> [(&'static str, String); 5] {
    [
        (
            "avutil",
            format!("avutil-{}.dll", types::LIBAVUTIL_VERSION_MAJOR),
        ),
        (
            "swresample",
            format!("swresample-{}.dll", types::LIBSWRESAMPLE_VERSION_MAJOR),
        ),
        (
            "swscale",
            format!("swscale-{}.dll", types::LIBSWSCALE_VERSION_MAJOR),
        ),
        (
            "avcodec",
            format!("avcodec-{}.dll", types::LIBAVCODEC_VERSION_MAJOR),
        ),
        (
            "avformat",
            format!("avformat-{}.dll", types::LIBAVFORMAT_VERSION_MAJOR),
        ),
    ]
}

impl SearchPaths {
    fn candidates(&self) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(custom) = &self.custom {
            dirs.push(custom.clone());
            dirs.push(custom.join("bin"));
        }
        if let Some(dir) = std::env::var_os("RIFT_FFMPEG_DIR") {
            dirs.push(PathBuf::from(dir));
        }
        if let Some(exe_dir) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
        {
            dirs.push(exe_dir.join("ffmpeg"));
            dirs.push(exe_dir.clone());
            // Development builds run from target/<profile>. Use the pinned build of
            // the workspace that contains the executable.
            if let Some(root) = exe_dir.ancestors().find(|a| a.join("Cargo.lock").is_file()) {
                dirs.push(root.join("third_party").join("ffmpeg").join("bin"));
            }
        }
        if self.allow_path
            && let Some(path) = std::env::var_os("PATH")
        {
            dirs.extend(std::env::split_paths(&path).filter(|p| p.is_absolute()));
        }
        let mut seen = std::collections::HashSet::new();
        dirs.retain(|d| seen.insert(d.clone()));
        dirs
    }
}

fn load_library(dir: &Path, file: &str) -> Result<libloading::Library> {
    let path = dir.join(file);
    // SAFETY: loading a DLL runs its initialisation code. The path is absolute,
    // the name includes the exact major version this crate was generated for, and
    // FFmpeg's DllMain has no preconditions.
    let lib = unsafe { winlib::Library::load_with_flags(&path, LOAD_FLAGS) };
    lib.map(Into::into).map_err(|e| {
        Error::new(ErrorKind::Backend, format!("{file} could not be loaded."))
            .with_detail(e.to_string())
    })
}

fn load_from(dir: &Path) -> Result<Ffmpeg> {
    let [util, resample, scale, codec, format] = library_names();
    let symbol_error = |e: libloading::Error| {
        Error::new(
            ErrorKind::Backend,
            "This FFmpeg build is missing required functions.",
        )
        .with_detail(e.to_string())
    };
    // SAFETY: the function tables are generated from the headers of the same major
    // version as the DLL that was just loaded by name, so the signatures match.
    let (util, resample, scale, codec, format) = unsafe {
        (
            AvUtil::from_library(load_library(dir, &util.1)?).map_err(symbol_error)?,
            SwResample::from_library(load_library(dir, &resample.1)?).map_err(symbol_error)?,
            SwScale::from_library(load_library(dir, &scale.1)?).map_err(symbol_error)?,
            AvCodec::from_library(load_library(dir, &codec.1)?).map_err(symbol_error)?,
            AvFormat::from_library(load_library(dir, &format.1)?).map_err(symbol_error)?,
        )
    };

    let text = |ptr: *const core::ffi::c_char| {
        if ptr.is_null() {
            String::new()
        } else {
            // SAFETY: FFmpeg returns pointers to static, terminated strings here.
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned()
        }
    };
    // SAFETY: these functions take no arguments and only return static data.
    let (version, license, configuration, codec_major, format_major) = unsafe {
        (
            text(util.av_version_info()),
            text(codec.avcodec_license()),
            text(codec.avcodec_configuration()),
            codec.avcodec_version() >> 16,
            format.avformat_version() >> 16,
        )
    };
    if codec_major != types::LIBAVCODEC_VERSION_MAJOR
        || format_major != types::LIBAVFORMAT_VERSION_MAJOR
    {
        return Err(Error::unsupported("This FFmpeg version is not supported.")
            .with_detail(format!("avcodec {codec_major}, avformat {format_major}")));
    }
    // The licence string distinguishes "LGPL version 3 or later" from "GPL ...".
    let gpl = license.starts_with("GPL") || license.starts_with("nonfree");
    let info = FfmpegInfo {
        version,
        license,
        gpl,
        directory: dir.display().to_string(),
        configuration,
    };
    Ok(Ffmpeg {
        util,
        codec,
        format,
        scale,
        resample,
        info,
    })
}

/// Loads FFmpeg if it is not loaded yet and returns it.
pub fn load(search: &SearchPaths) -> Result<&'static Ffmpeg> {
    let _guard = LOAD_LOCK.lock();
    if let Some(ff) = INSTANCE.get() {
        return Ok(ff);
    }
    let names = library_names();
    let mut reasons = Vec::new();
    for dir in search.candidates() {
        if !names.iter().all(|(_, file)| dir.join(file).is_file()) {
            continue;
        }
        match load_from(&dir) {
            Ok(ff) => {
                tracing::info!(
                    version = %ff.info.version, license = %ff.info.license,
                    directory = %ff.info.directory, "FFmpeg loaded"
                );
                let ff = INSTANCE.get_or_init(|| ff);
                crate::log::install(ff);
                // SAFETY: documented as safe to call once before network use.
                unsafe { ff.format.avformat_network_init() };
                return Ok(ff);
            }
            Err(e) => {
                tracing::warn!(directory = %dir.display(), error = %e.log_line(), "FFmpeg candidate rejected");
                reasons.push(format!("{}: {}", dir.display(), e.log_line()));
            }
        }
    }
    let detail = if reasons.is_empty() {
        format!("Looked for {}", names.map(|(_, f)| f).join(", "))
    } else {
        reasons.join("; ")
    };
    Err(missing().with_detail(detail))
}

fn missing() -> Error {
    Error::new(
        ErrorKind::Unsupported,
        "FFmpeg was not found. Recording, streaming and media files need it. \
         Choose an FFmpeg 9 shared build in Settings > Advanced, or reinstall Rift Studio.",
    )
}

/// The loaded FFmpeg, if any.
pub fn loaded() -> Option<&'static Ffmpeg> {
    INSTANCE.get()
}

/// The loaded FFmpeg, or an error explaining that it is unavailable.
pub fn require() -> Result<&'static Ffmpeg> {
    loaded().ok_or_else(missing)
}

impl Ffmpeg {
    pub fn info(&self) -> &FfmpegInfo {
        &self.info
    }
}
