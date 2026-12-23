// SPDX-License-Identifier: 0BSD
//! Edit only the requested TOML value and preserve the original file layout.
use std::collections::BTreeMap;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    ops::Range,
    path::Path,
};
use toml::Spanned;

pub(super) const DEFAULT_SETTINGS: &str = include_str!("../../defaults/openworms.toml");

pub(super) fn save(path: &Path, section: &str, key: &str, value: toml::Value) -> io::Result<()> {
    type Fields = BTreeMap<String, Spanned<toml::Value>>;
    update(path, |source| {
        let sections: BTreeMap<String, Spanned<Fields>> =
            toml::from_str(source).map_err(io::Error::other)?;
        let table = sections.get(section);
        let field = table.and_then(|table| table.get_ref().get(key));
        replace(
            source,
            section,
            key,
            &value.to_string(),
            table.map(Spanned::span),
            field.map(Spanned::span),
        )
    })
}

pub(super) fn replace(
    source: &str,
    section: &str,
    key: &str,
    value: &str,
    table: Option<Range<usize>>,
    field: Option<Range<usize>>,
) -> io::Result<String> {
    let nl = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut result = source.to_owned();
    if let Some(span) = field {
        result.replace_range(span, value);
    } else {
        let entry = format!("{key} = {value}");
        let dotted = format!("{section}.{entry}{nl}{source}");
        if toml::from_str::<toml::Table>(&dotted).is_ok() {
            return Ok(dotted);
        }
        let span = table.ok_or_else(|| io::Error::other("cannot locate TOML table"))?;
        if source[span.clone()].starts_with('{') {
            let at = span.start + 1;
            let comma = if source[at..span.end].trim_start().starts_with('}') {
                ""
            } else {
                ","
            };
            result.insert_str(at, &format!(" {entry}{comma}"));
        } else {
            let at = source[span.start..]
                .find('\n')
                .map_or(source.len(), |i| span.start + i + 1);
            let before = if source[..at].ends_with('\n') { "" } else { nl };
            result.insert_str(at, &format!("{before}{entry}{nl}"));
        }
    }
    let parsed = toml::from_str::<toml::Table>(&result).map_err(io::Error::other)?;
    if parsed.get(section).and_then(|t| t.get(key)).is_none() {
        return Err(io::Error::other("cannot locate TOML field"));
    }
    Ok(result)
}

pub(super) fn update(
    path: &Path,
    patch: impl FnOnce(&str) -> io::Result<String>,
) -> io::Result<()> {
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) if error.kind() == io::ErrorKind::NotFound => DEFAULT_SETTINGS.into(),
        Err(error) => return Err(error),
    };
    let (bom, text) = source
        .strip_prefix('\u{feff}')
        .map_or(("", source.as_str()), |s| ("\u{feff}", s));
    let updated = format!("{bom}{}", patch(text)?);
    if updated == source {
        return Ok(());
    }
    super::AppSettings::parse(&updated).map_err(io::Error::other)?;
    write_atomic(path, &updated)
}

pub(super) fn write_atomic(path: &Path, updated: &str) -> io::Result<()> {
    let dir = path.parent().expect("settings path has a parent");
    fs::create_dir_all(dir)?;
    let temp_path = dir.join(format!(".openworms.{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp_path)?;
    let result = (|| {
        file.write_all(updated.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp_path);
    }
    result
}
