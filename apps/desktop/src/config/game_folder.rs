// SPDX-License-Identifier: 0BSD
//! First-run choice for the optional original game files.
use serde::{Deserialize, Deserializer, de::Error};
use std::{
    io,
    path::{Path, PathBuf},
};
use toml::{Spanned, Value};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum GameFolder {
    #[default]
    Prompt,
    Skipped,
    Configured(PathBuf),
}

impl<'de> Deserialize<'de> for GameFolder {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Choice {
            Folder(PathBuf),
            Boolean(bool),
        }
        match Choice::deserialize(input)? {
            Choice::Folder(path) if path.as_os_str().is_empty() => Ok(Self::Prompt),
            Choice::Folder(path) => Ok(Self::Configured(path)),
            Choice::Boolean(false) => Ok(Self::Skipped),
            Choice::Boolean(true) => Err(D::Error::custom(
                "game_folder must be a path, empty string, or false",
            )),
        }
    }
}

#[derive(Deserialize)]
struct FolderLocation {
    resources: Option<Spanned<ResourceFields>>,
}

#[derive(Deserialize)]
struct ResourceFields {
    game_folder: Option<Spanned<GameFolder>>,
}

fn locations(source: &str) -> io::Result<FolderLocation> {
    toml::from_str(source).map_err(io::Error::other)
}

fn replace_game_folder(source: &str, folder: Option<&Path>) -> io::Result<String> {
    let value = match folder {
        Some(folder) => Value::String(
            folder
                .to_str()
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "game folder path is not valid Unicode",
                    )
                })?
                .to_owned(),
        ),
        None => Value::Boolean(false),
    }
    .to_string();
    let resources = locations(source)?.resources;
    if let Some(field) = resources
        .as_ref()
        .and_then(|r| r.get_ref().game_folder.as_ref())
        && field.get_ref() != &GameFolder::Prompt
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the game folder was set in another window",
        ));
    }
    super::settings_file::replace(
        source,
        "resources",
        "game_folder",
        &value,
        resources.as_ref().map(Spanned::span),
        resources
            .and_then(|r| r.into_inner().game_folder)
            .map(|v| v.span()),
    )
}

pub(super) fn save(path: &Path, folder: Option<&Path>) -> io::Result<()> {
    super::settings_file::update(path, |source| replace_game_folder(source, folder))
}
