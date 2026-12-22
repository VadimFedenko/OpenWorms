// SPDX-License-Identifier: 0BSD
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use ow_themes::PackSource;
impl PackSource for DataOverlay {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        DataOverlay::read(self, path)
    }
}

/// Resolves client resources under the W:A installation layout.
///
/// Each configured root can contain `Data/` and `User/`, including standard
/// `User/Games`, `Schemes`, `SavedLevels`, `Speech`, `Flags`, `Graves`, and
/// `RoundTeamRoster` subdirectories. Keep the source used for match setup separate so
/// changing client packs cannot change the resources used by the simulation.
#[derive(Clone, Debug)]
pub struct DataOverlay {
    base: Option<PathBuf>,
    graphics_pack: Option<PathBuf>,
    user_overrides: Option<PathBuf>,
}

impl DataOverlay {
    pub fn new(base: Option<&Path>) -> Self {
        Self {
            base: base.map(Path::to_path_buf),
            graphics_pack: None,
            user_overrides: None,
        }
    }

    pub fn base(&self) -> Option<&Path> {
        self.base.as_deref()
    }

    pub fn with_graphics_pack(mut self, root: impl Into<PathBuf>) -> Self {
        self.graphics_pack = Some(root.into());
        self
    }

    pub fn with_user_overrides(mut self, root: impl Into<PathBuf>) -> Self {
        self.user_overrides = Some(root.into());
        self
    }

    /// Looks up a file or directory using either separator and ASCII-insensitive
    /// matching. User overrides take priority, followed by graphics pack and base.
    pub fn resolve(&self, path: &str) -> io::Result<PathBuf> {
        let path_components: Vec<_> = path.split(['/', '\\']).collect();
        let standard_root = path_components[0].eq_ignore_ascii_case("Data")
            || path_components[0].eq_ignore_ascii_case("User");
        if !standard_root
            || path_components
                .iter()
                .any(|part| matches!(*part, "" | "." | "..") || part.contains([':', '\0']))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected an installation-relative Data or User path",
            ));
        }

        let roots = [
            self.user_overrides.as_deref(),
            self.graphics_pack.as_deref(),
            self.base.as_deref(),
        ];
        for root in roots
            .into_iter()
            .flatten()
            .filter(|root| !root.as_os_str().is_empty())
        {
            match resolve_path(root, &path_components) {
                Ok(file) => return Ok(file),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("client resource '{path}' was not found"),
        ))
    }

    pub fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        fs::read(self.resolve(path)?)
    }
}

fn resolve_path(root: &Path, path_components: &[&str]) -> io::Result<PathBuf> {
    let root = root.canonicalize()?;
    let mut path = root.clone();
    for &part in path_components {
        let direct = path.join(part);
        path = match direct.canonicalize() {
            Ok(found) => found,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let mut matched: Option<PathBuf> = None;
                for entry in path.read_dir()? {
                    let entry = entry?;
                    if entry.file_name().eq_ignore_ascii_case(part) {
                        let candidate = entry.path();
                        // Keep the result independent of directory iteration order.
                        if matched
                            .as_ref()
                            .is_none_or(|previous| candidate < *previous)
                        {
                            matched = Some(candidate);
                        }
                    }
                }
                matched.ok_or(error)?.canonicalize()?
            }
            Err(error) => return Err(error),
        };
        if !path.starts_with(&root) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "client resource resolves outside its overlay root",
            ));
        }
    }
    Ok(path)
}

use std::{fs::File, io::Read};
/// Recognize a nearby installation for optional artwork without reading
/// any archives beyond their four-byte format signature.
pub fn has_graphics_at(root: &Path) -> bool {
    let source = DataOverlay::new(Some(root));
    ["Data/Gfx/Gfx1.dir", "Data/Gfx/Gfx0.dir", "Data/Gfx/Gfx.dir"]
        .iter()
        .any(|path| {
            let mut magic = [0; 4];
            source
                .resolve(path)
                .and_then(File::open)
                .and_then(|mut file| file.read_exact(&mut magic))
                .is_ok()
                && &magic == b"DIR\x1a"
        })
}

impl ow_audio::PackSource for DataOverlay {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        DataOverlay::read(self, path)
    }
}
