// SPDX-License-Identifier: 0BSD
//! Discovery and explicit loading of presentation text catalogs.
use ow_scene::Language;
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

pub struct Languages {
    files: BTreeMap<String, PathBuf>,
}

impl Languages {
    /// Scan one directory for UTF-8 .lang catalogs. English is always available.
    pub fn discover(directory: &Path) -> io::Result<Self> {
        Self::discover_with_fallback(directory, None)
    }

    pub(super) fn discover_with_fallback(
        directory: &Path,
        previous: Option<&Path>,
    ) -> io::Result<Self> {
        let mut files = BTreeMap::new();
        for directory in std::iter::once(directory).chain(previous) {
            Self::scan(directory, &mut files)?;
        }
        Ok(Self { files })
    }

    fn scan(directory: &Path, files: &mut BTreeMap<String, PathBuf>) -> io::Result<()> {
        let paths = match fs::read_dir(directory) {
            Ok(paths) => paths,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let mut candidates = Vec::new();
        for entry in paths {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let path = entry.path();
            if !path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lang"))
            {
                continue;
            }
            if let Some(id) = path
                .file_stem()
                .and_then(|name| name.to_str())
                .filter(|id| !id.is_empty())
            {
                candidates.push((id.to_owned(), path));
            }
        }
        candidates.sort_unstable();
        for (id, path) in candidates {
            files.entry(id.to_ascii_lowercase()).or_insert(path);
        }
        Ok(())
    }

    /// Stable IDs for a language picker, independent of any command-line arguments.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        core::iter::once("english").chain(
            self.files
                .keys()
                .filter(|id| id.as_str() != "english")
                .map(String::as_str),
        )
    }

    pub fn load(&self, id: &str) -> io::Result<Language> {
        if let Some(path) = self.files.get(&id.to_ascii_lowercase()) {
            let source = fs::read_to_string(path)?;
            Language::from_source(&source)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        } else if id.eq_ignore_ascii_case("english") {
            Ok(Language::default())
        } else {
            Err(io::Error::from(io::ErrorKind::NotFound))
        }
    }
}
