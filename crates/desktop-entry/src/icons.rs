//! Finding the file behind an entry's `Icon`, after the freedesktop Icon Theme
//! layout. Only formats a Frontend can be expected to read are returned.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// Sizes nearest what a list row wants come first.
const SIZES: [u32; 10] = [48, 64, 32, 96, 128, 256, 512, 24, 22, 16];

#[derive(Debug, Clone)]
pub struct Icons {
    /// Directories holding themes, most preferred first.
    bases: Vec<PathBuf>,
    themes: Vec<String>,
    /// Directories holding loose icon files.
    loose: Vec<PathBuf>,
}

impl Icons {
    /// The user's directories and theme, then the system's.
    pub fn from_environment() -> Self {
        let home = env::var_os("HOME").map(PathBuf::from);
        let data: Vec<PathBuf> = crate::application_dirs()
            .iter()
            .filter_map(|dir| dir.parent().map(Path::to_path_buf))
            .collect();
        let configured = home
            .as_ref()
            .and_then(|home| fs::read_to_string(home.join(".config/gtk-3.0/settings.ini")).ok())
            .and_then(|settings| {
                settings.lines().find_map(|line| {
                    let (key, value) = line.split_once('=')?;
                    (key.trim() == "gtk-icon-theme-name").then(|| value.trim().to_string())
                })
            });
        let bases = home
            .iter()
            .map(|home| home.join(".icons"))
            .chain(data.iter().map(|dir| dir.join("icons")))
            .collect();
        let loose = data.iter().map(|dir| dir.join("pixmaps")).collect();
        Self::new(bases, configured, loose)
    }

    pub fn new(bases: Vec<PathBuf>, theme: Option<String>, loose: Vec<PathBuf>) -> Self {
        // `hicolor` is where applications install their own; the rest are
        // common themes that fill gaps.
        let themes = theme
            .into_iter()
            .chain(["hicolor", "Adwaita", "breeze"].map(str::to_string))
            .collect();
        Self {
            bases,
            themes,
            loose,
        }
    }

    /// The file for `icon`, which is a name or an absolute path.
    pub fn find(&self, icon: &str) -> Option<PathBuf> {
        let path = Path::new(icon);
        if path.is_absolute() {
            let readable = path
                .extension()
                .is_some_and(|kind| kind != "xpm" && path.is_file());
            return readable.then(|| path.to_path_buf());
        }
        // A name with a separator could climb out of the theme directories.
        if icon.is_empty() || icon.contains('/') {
            return None;
        }
        let png = format!("{icon}.png");
        let svg = format!("{icon}.svg");
        for theme in &self.themes {
            for base in &self.bases {
                let theme = base.join(theme);
                if !theme.is_dir() {
                    continue;
                }
                let sized = SIZES
                    .iter()
                    .map(|size| theme.join(format!("{size}x{size}/apps/{png}")));
                let scalable = [
                    theme.join("scalable/apps").join(&svg),
                    theme.join("apps/48").join(&svg),
                ];
                if let Some(found) = sized.chain(scalable).find(|file| file.is_file()) {
                    return Some(found);
                }
            }
        }
        self.loose
            .iter()
            .flat_map(|dir| [dir.join(&png), dir.join(&svg)])
            .find(|file| file.is_file())
    }
}
