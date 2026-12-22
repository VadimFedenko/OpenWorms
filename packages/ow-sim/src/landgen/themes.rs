// SPDX-License-Identifier: 0BSD
//! Resolve built-in and custom terrain resources without loading files.
use super::BuildError;
use alloc::{format, string::String};
pub fn uses_christmas_theme_rotation(month: i32, day: i32) -> bool {
    (month, day) == (12, 25)
}
pub fn named_map_is_cavern(name: &str) -> bool {
    matches!(name, "Horny" | "Tech" | "Junk")
}
pub fn named_landscape_path(name: &str, root: &str) -> String {
    format!("{root}\\Image\\{name}.img")
}

pub fn terrain_theme_directory(
    terrain: u32,
    custom: bool,
    root: &str,
) -> Result<String, BuildError> {
    const THEMES: [&str; 29] = [
        "-Beach",
        "-Desert",
        "-Farm",
        "-Forest",
        "-Hell",
        "Art",
        "Cheese",
        "Construction",
        "Desert",
        "Dungeon",
        "Easter",
        "Forest",
        "Fruit",
        "Gulf",
        "Hell",
        "Hospital",
        "Jungle",
        "Manhattan",
        "Medieval",
        "Music",
        "Pirate",
        "Snow",
        "Space",
        "Sports",
        "Tentacle",
        "Time",
        "Tools",
        "Tribal",
        "Urban",
    ];
    let name = usize::try_from(terrain)
        .ok()
        .and_then(|i| THEMES.get(i))
        .ok_or(BuildError::UnrecognizedTerrainTheme)?;
    let dir = if custom { "Custom" } else { "Level" };
    Ok(format!("{root}\\{dir}\\{name}"))
}
