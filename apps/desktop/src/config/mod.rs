// SPDX-License-Identifier: 0BSD
//! External configuration for a replay host, independent of the renderer.
mod game_folder;
mod languages;
mod migration;
mod settings_file;

pub use game_folder::GameFolder;
pub use languages::Languages;
use ow_sim::init::{HostConfigurationFlags, LegacyRubberWormPolicy};
use serde::Deserialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const MAX_FPS: u32 = 1_000_000_000;

#[derive(Clone, Debug)]
pub struct Assets {
    root: PathBuf,
    previous: Option<PathBuf>,
}

impl Assets {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let previous = root.parent().map(|directory| directory.join("assets"));
        Self { root, previous }
    }

    /// Find a portable User directory without depending on the working directory.
    pub fn for_executable(executable: &Path) -> Self {
        let directory = executable
            .parent()
            .expect("executable has a parent directory");
        let adjacent = directory.join("User");
        if directory.join("WA.exe").is_file() {
            return Self {
                root: directory.join("OpenWorms/User"),
                previous: Some(directory.join("assets")),
            };
        }
        if adjacent.join("openworms.toml").is_file()
            || adjacent.join("Mods/Graphics").is_dir()
            || directory.join("assets/config/openworms.toml").is_file()
        {
            return Self::new(adjacent);
        }
        let workspace = directory.ancestors().skip(1).find(|path| {
            path.join("Cargo.toml").is_file()
                && path.join("apps/desktop/Cargo.toml").is_file()
                && path.join("User/Mods/Graphics").is_dir()
        });
        Self::new(workspace.map_or(adjacent, |root| root.join("User")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn migrate_settings(&self) -> io::Result<()> {
        if let Some(previous) = &self.previous {
            migration::settings(previous, &self.settings_path())?;
        }
        Ok(())
    }

    /// Handle a fresh default file copied over an older portable distribution.
    pub fn previous_settings_conflict(&self) -> Option<PathBuf> {
        let path = self.previous.as_ref()?.join("config/openworms.toml");
        let current = fs::read_to_string(self.settings_path()).ok()?;
        (current == settings_file::DEFAULT_SETTINGS && fs::read_to_string(&path).ok()? != current)
            .then_some(path)
    }

    pub fn save_game_folder(&self, folder: Option<&Path>) -> io::Result<()> {
        self.migrate_settings()?;
        game_folder::save(&self.settings_path(), folder)
    }

    pub fn save_volume(&self, volume: u32) -> io::Result<()> {
        self.migrate_settings()?;
        settings_file::save(
            &self.settings_path(),
            "audio",
            "volume",
            toml::Value::from(i64::from(volume)),
        )
    }

    pub fn save_replay_volume(&self, volume: u32) -> io::Result<()> {
        self.migrate_settings()?;
        settings_file::save(
            &self.settings_path(),
            "audio",
            "replay_volume",
            toml::Value::from(i64::from(volume)),
        )
    }

    pub fn save_graphics(&self, choice: &str) -> io::Result<()> {
        self.migrate_settings()?;
        settings_file::save(
            &self.settings_path(),
            "display",
            "graphics",
            toml::Value::from(choice),
        )
    }

    pub fn save_free_camera(&self, enabled: bool) -> io::Result<()> {
        self.migrate_settings()?;
        settings_file::save(
            &self.settings_path(),
            "display",
            "free_camera",
            toml::Value::from(enabled),
        )
    }

    pub fn save_replay_folder(&self, folder: &Path) -> io::Result<()> {
        self.migrate_settings()?;
        let path = folder
            .to_str()
            .ok_or_else(|| io::Error::other("Non-Unicode replay folder"))?;
        settings_file::save(
            &self.settings_path(),
            "replay",
            "folder",
            toml::Value::from(path),
        )
    }

    pub fn settings_path(&self) -> PathBuf {
        self.root.join("openworms.toml")
    }

    pub fn controls_path(&self) -> PathBuf {
        self.root.join("controls.cfg")
    }

    pub fn previous_controls(&self) -> Option<PathBuf> {
        self.previous
            .as_ref()
            .map(|p| p.join("config/controls.cfg"))
    }

    pub fn languages(&self) -> io::Result<Languages> {
        let dir = self.language_directory();
        let fallback = self.previous.as_ref().map(|p| p.join("language"));
        Languages::discover_with_fallback(&dir, fallback.as_deref())
    }

    pub fn language_directory(&self) -> PathBuf {
        self.root.join("Languages")
    }

    fn resolve(root: &Path, path: &mut Option<PathBuf>) {
        if let Some(path) = path.as_mut()
            && !path.as_os_str().is_empty()
            && path.is_relative()
        {
            *path = root.join(&*path);
        }
    }

    pub fn load_settings(&self) -> io::Result<AppSettings> {
        let current = self.settings_path();
        let previous = self
            .previous
            .as_ref()
            .map(|root| (root.as_path(), root.join("config/openworms.toml")));
        let (root, path, source) = match fs::read_to_string(&current) {
            Ok(source) => (self.root.as_path(), current, source),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let Some((root, path)) = previous else {
                    return Ok(AppSettings::default());
                };
                match fs::read_to_string(&path) {
                    Ok(source) => (root, path, source),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        return Ok(AppSettings::default());
                    }
                    Err(error) => return Err(error),
                }
            }
            Err(error) => return Err(error),
        };
        let mut settings = AppSettings::parse(&source).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {error}", path.display()),
            )
        })?;
        if let GameFolder::Configured(folder) = &mut settings.resources.game_folder
            && folder.is_relative()
        {
            *folder = root.join(&*folder);
        }
        for path in [
            &mut settings.display.pack,
            &mut settings.replay.folder,
            &mut settings.resources.overrides,
            &mut settings.audio.sound_pack,
            &mut settings.capture.screenshots,
            &mut settings.capture.maps,
        ] {
            Self::resolve(root, path);
        }
        if let Some(speech) = settings.audio.speech.as_mut()
            && (speech.contains(['/', '\\', ':']) || speech.starts_with('.'))
            && Path::new(speech).is_relative()
        {
            *speech = root.join(&*speech).to_string_lossy().into_owned();
        }
        Ok(settings)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppSettings {
    pub interface: Interface,
    pub resources: Resources,
    pub display: Display,
    pub audio: Audio,
    pub replay: Replay,
    pub capture: Capture,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Interface {
    pub language: String,
}
impl Default for Interface {
    fn default() -> Self {
        Self {
            language: "english".into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Resources {
    pub game_folder: GameFolder,
    pub overrides: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Display {
    pub graphics: String,
    pub pack: Option<PathBuf>,
    pub fps: Option<u32>,
    pub interpolation: bool,
    pub free_camera: bool,
    pub background: Option<bool>,
    pub window_width: i32,
    pub window_height: i32,
    pub hud: bool,
    pub chat: bool,
    pub inventory: Option<bool>,
    pub worm_info: WormLabels,
    pub worm_info_opaque: bool,
    pub team_status_autohide: bool,
    pub round_clock: bool,
    pub extra_info: bool,
    #[serde(rename = "camera")]
    pub legacy_camera: Option<String>,
}
impl Default for Display {
    fn default() -> Self {
        Self {
            graphics: "legacy".into(),
            pack: None,
            fps: None,
            interpolation: true,
            free_camera: ow_viewer::DEFAULT_FREE_CAMERA,
            background: None,
            window_width: 1280,
            window_height: 820,
            hud: true,
            chat: false,
            inventory: None,
            worm_info: WormLabels::Full,
            worm_info_opaque: true,
            team_status_autohide: false,
            round_clock: true,
            extra_info: true,
            legacy_camera: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WormLabels {
    #[default]
    Full,
    #[serde(alias = "name")]
    HealthAndName,
    Health,
    Hidden,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Audio {
    pub enabled: bool,
    pub sound_pack: Option<PathBuf>,
    pub speech: Option<String>,
    pub volume: u32,
    pub replay_volume: Option<u32>,
    pub music_volume: u32,
}
impl Default for Audio {
    fn default() -> Self {
        Self {
            enabled: true,
            sound_pack: None,
            speech: None,
            volume: 100,
            replay_volume: None,
            music_volume: 50,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Replay {
    pub folder: Option<PathBuf>,
    pub legacy_rubberworm: LegacyRubberWorm,
    pub seek_step_frames: usize,
}

impl Default for Replay {
    fn default() -> Self {
        Self {
            folder: None,
            legacy_rubberworm: LegacyRubberWorm::Auto,
            seek_step_frames: 250,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LegacyRubberWorm {
    #[default]
    Auto,
    Off,
}

impl Replay {
    pub fn browse_folder(&self, game: Option<&Path>) -> Option<PathBuf> {
        self.folder
            .as_ref()
            .filter(|dir| dir.is_dir())
            .cloned()
            .or_else(|| {
                game.map(|root| root.join("User/Games"))
                    .filter(|dir| dir.is_dir())
            })
    }

    pub fn host_flags(&self) -> HostConfigurationFlags {
        HostConfigurationFlags {
            legacy_rubberworm: match self.legacy_rubberworm {
                LegacyRubberWorm::Auto => LegacyRubberWormPolicy::FromReplay,
                LegacyRubberWorm::Off => LegacyRubberWormPolicy::Off,
            },
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Capture {
    pub screenshots: Option<PathBuf>,
    pub maps: Option<PathBuf>,
}

impl AppSettings {
    /// Graphics and sound never supply the stock game's physics data.
    pub fn load_replay(
        &self,
        bytes: &[u8],
    ) -> Result<(ow_setup::LoadedReplay, ow_setup::LandscapeArtwork), ow_setup::RoundSetupError>
    {
        self.load_replay_with_original_maps(bytes, None)
    }

    /// Use the selected installation only to resolve a map named by the recording.
    pub fn load_replay_with_original_maps(
        &self,
        bytes: &[u8],
        game_folder: Option<&Path>,
    ) -> Result<(ow_setup::LoadedReplay, ow_setup::LandscapeArtwork), ow_setup::RoundSetupError>
    {
        use ow_setup::RoundSetupError;
        ow_setup::load_replay_with_map_source(bytes, self.replay.host_flags(), |name| {
            let path = ow_setup::named_map_path(name)?;
            let Some(folder) = game_folder else {
                return Ok(None);
            };
            // No graphics pack or presentation override can replace this match input.
            let original = crate::overlay::DataOverlay::new(Some(folder));
            match original.read(&path) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) =>
                {
                    Ok(None)
                }
                Err(error) => Err(RoundSetupError::InvalidResource(format!("{path}: {error}"))),
            }
        })
    }

    pub fn parse(source: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let settings: Self = toml::from_str(source.trim_start_matches('\u{feff}'))?;
        if settings.display.fps.is_some_and(|fps| fps > MAX_FPS) {
            return Err("display.fps must be omitted or between 0 and 1000000000".into());
        }
        if !(320..=16384).contains(&settings.display.window_width)
            || !(240..=16384).contains(&settings.display.window_height)
        {
            return Err("window size must be within 320x240 and 16384x16384".into());
        }
        if settings.audio.replay_volume.is_some_and(|v| v > 100) {
            return Err("audio.replay_volume must be between 0 and 100".into());
        }
        if settings.audio.volume > 100 || settings.audio.music_volume > 100 {
            return Err("audio.volume and audio.music_volume must be between 0 and 100".into());
        }
        if settings.replay.seek_step_frames == 0 {
            return Err("replay.seek_step_frames must be positive".into());
        }
        if settings.interface.language.trim().is_empty() {
            return Err("interface.language must not be empty".into());
        }
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn free_camera_defaults_on_and_persists_without_changing_other_settings() {
        let root = std::env::temp_dir().join(format!("openworms-camera-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let assets = Assets::new(&root);
        let file = assets.settings_path();
        fs::write(&file, "[display]\ninterpolation = false # keep\n").unwrap();
        assert!(assets.load_settings().unwrap().display.free_camera);
        assets.save_free_camera(false).unwrap();
        let settings = assets.load_settings().unwrap();
        assert!(!settings.display.free_camera);
        assert!(!settings.display.interpolation);
        assets.save_free_camera(true).unwrap();
        assert!(assets.load_settings().unwrap().display.free_camera);
        assert!(fs::read_to_string(&file).unwrap().contains("# keep"));
        fs::remove_file(file).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn replay_volume_is_independent_and_preserves_existing_settings() {
        let root = std::env::temp_dir().join(format!("openworms-volume-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let assets = Assets::new(&root);
        let file = assets.settings_path();
        fs::write(&file, "[audio]\nvolume = 37 # game\nmusic_volume = 19\n").unwrap();
        assert_eq!(assets.load_settings().unwrap().audio.replay_volume, None);
        assets.save_replay_volume(0).unwrap();
        let settings = assets.load_settings().unwrap().audio;
        assert_eq!(
            (
                settings.volume,
                settings.music_volume,
                settings.replay_volume
            ),
            (37, 19, Some(0))
        );
        assets.save_volume(73).unwrap();
        assert_eq!(assets.load_settings().unwrap().audio.replay_volume, Some(0));
        assert!(fs::read_to_string(&file).unwrap().contains("# game"));
        assert!(AppSettings::parse("[audio]\nreplay_volume = 101").is_err());
        fs::remove_file(file).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
