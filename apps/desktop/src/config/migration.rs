// SPDX-License-Identifier: 0BSD
//! Read previous settings without redirecting paths to the new directory.
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};
use toml::{Spanned, Value};

const PATHS: &[(&str, &str)] = &[
    ("resources", "game_folder"),
    ("resources", "overrides"),
    ("display", "pack"),
    ("audio", "sound_pack"),
    ("audio", "speech"),
    ("capture", "screenshots"),
    ("capture", "maps"),
    ("replay", "folder"),
];

pub(super) fn rebased(source: &str, previous: &Path) -> io::Result<String> {
    super::AppSettings::parse(source).map_err(io::Error::other)?;
    let (bom, source) = source
        .strip_prefix('\u{feff}')
        .map_or(("", source), |s| ("\u{feff}", s));
    let fields = toml::from_str::<BTreeMap<String, BTreeMap<String, Spanned<Value>>>>(source)
        .map_err(io::Error::other)?;
    let mut edits = Vec::new();
    for &(table, name) in PATHS {
        let Some(field) = fields.get(table).and_then(|fields| fields.get(name)) else {
            continue;
        };
        let Some(path) = field.get_ref().as_str() else {
            continue;
        };
        if (table, name) == ("audio", "speech")
            && !(path.contains(['/', '\\', ':']) || path.starts_with('.'))
        {
            continue;
        }
        if !path.is_empty() && Path::new(path).is_relative() {
            let replacement = previous.join(path);
            let text = replacement
                .to_str()
                .ok_or_else(|| io::Error::other("non-Unicode settings path"))?;
            edits.push((field.span(), Value::String(text.to_owned()).to_string()));
        }
    }
    edits.sort_unstable_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut updated = source.to_owned();
    for (span, value) in edits {
        updated.replace_range(span, &value);
    }
    Ok(format!("{bom}{updated}"))
}

pub(super) fn settings(previous: &Path, destination: &Path) -> io::Result<()> {
    if destination.exists() {
        return Ok(());
    }
    let source = match fs::read_to_string(previous.join("config/openworms.toml")) {
        Ok(source) => source,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let updated = rebased(&source, previous)?;
    let directory = destination.parent().expect("settings path has a parent");
    fs::create_dir_all(directory)?;
    let temporary = directory.join(format!(".openworms-migration.{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)?;
    let result = (|| {
        file.write_all(updated.as_bytes())?;
        file.sync_all()?;
        drop(file);
        // Never replace settings created by a simultaneous launch.
        match fs::hard_link(&temporary, destination) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            result => result,
        }
    })();
    let _ = fs::remove_file(temporary);
    result
}
