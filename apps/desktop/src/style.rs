// SPDX-License-Identifier: 0BSD
//! Discover external recipe manifests without touching game files.
use ow_themes::external::{
    Bundle, GraphicsManifest, GraphicsRecipe, MAX_BYTES, MAX_MANIFEST_BYTES, MAX_PROGRAM_BYTES,
    validate_program_file,
};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
}

fn bounded(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    let mut buffer = Vec::new();
    fs::File::open(path)?
        .take(max as u64 + 1)
        .read_to_end(&mut buffer)?;
    if buffer.len() > max {
        return Err(io::Error::other("File exceeds graphics pack budget"));
    }
    Ok(buffer)
}

fn checked(path: &Path) -> Result<fs::Metadata, String> {
    let metadata = path
        .symlink_metadata()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err("Reparse point in pack".into());
        }
    }
    if metadata.is_symlink() {
        return Err("Linked pack resource".into());
    }
    Ok(metadata)
}

enum Files {
    Folder(PathBuf),
    Archive(Bundle),
}

fn read_pack(path: &Path) -> Result<(GraphicsManifest, Files), String> {
    let kind = checked(path)?;
    if kind.is_file()
        && path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("zip"))
    {
        let bytes = bounded(path, MAX_BYTES).map_err(|e| e.to_string())?;
        let bundle = Bundle::unzip(&bytes)?;
        return Ok((bundle.manifest()?, Files::Archive(bundle)));
    }
    let file = if kind.is_dir() {
        path.join("pack.toml")
    } else {
        path.to_owned()
    };
    if !checked(&file)?.is_file() {
        return Err("Expected pack.toml".into());
    }
    let bytes = bounded(&file, MAX_MANIFEST_BYTES).map_err(|e| e.to_string())?;
    let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    Ok((
        GraphicsManifest::parse(text)?,
        Files::Folder(file.with_file_name("draw.wasm")),
    ))
}

pub fn load(path: &Path) -> Result<GraphicsRecipe, String> {
    read_pack(path)?.0.data_only()
}

pub fn pick(path: &Path) -> Result<(GraphicsRecipe, Option<Vec<u8>>), String> {
    let (manifest, files) = read_pack(path)?;
    let module = if manifest.has_program {
        Some(match files {
            Files::Archive(bundle) => bundle.program()?,
            Files::Folder(file) => {
                if !checked(&file)?.is_file() {
                    return Err("Expected draw.wasm".into());
                }
                validate_program_file(
                    bounded(&file, MAX_PROGRAM_BYTES).map_err(|e| e.to_string())?,
                )?
            }
        })
    } else {
        None
    };
    Ok((manifest.recipe, module))
}

pub fn entry(path: &Path) -> Result<Entry, String> {
    load(path).map(|recipe| catalog_entry(path, recipe))
}

fn catalog_entry(path: &Path, recipe: GraphicsRecipe) -> Entry {
    Entry {
        id: recipe.id,
        name: recipe.name,
        path: path.to_owned(),
    }
}

#[derive(Default)]
pub struct Catalog {
    pub packs: Vec<Entry>,
    pub issues: Vec<String>,
}

pub fn catalog(root: &Path) -> Catalog {
    let mut catalog = Catalog::default();
    let entries = match root.read_dir() {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return catalog,
        Err(error) => {
            catalog.issues.push(format!("{}: {error}", root.display()));
            return catalog;
        }
    };
    let mut groups = BTreeMap::<String, Vec<Entry>>::new();
    let mut scanned = 0;
    for dir in entries {
        let path = match dir {
            Ok(dir) => dir.path(),
            Err(error) => {
                catalog.issues.push(format!("{}: {error}", root.display()));
                continue;
            }
        };
        let archive_or_manifest = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip") || ext.eq_ignore_ascii_case("toml"));
        if !archive_or_manifest && !path.is_dir() {
            continue;
        }
        if scanned == 128 {
            catalog.issues.push(format!(
                "{}: stopped scanning at the 128-pack limit",
                root.display()
            ));
            break;
        }
        scanned += 1;
        match read_pack(&path) {
            Ok((manifest, _)) if manifest.has_program => {}
            Ok((manifest, _)) => {
                let pack = catalog_entry(&path, manifest.recipe);
                groups.entry(pack.id.clone()).or_default().push(pack);
            }
            Err(error) => catalog.issues.push(format!("{}: {error}", path.display())),
        }
    }
    for (id, mut entries) in groups {
        if entries.len() == 1 {
            catalog.packs.append(&mut entries);
        } else {
            for entry in entries {
                catalog.issues.push(format!(
                    "{}: duplicate graphics pack ID {id:?}",
                    entry.path.display()
                ));
            }
        }
    }
    catalog.issues.sort_unstable();
    catalog
}
