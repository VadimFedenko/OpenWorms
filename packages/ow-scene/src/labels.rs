// SPDX-License-Identifier: 0BSD
//! Text catalogs for the presentation layer.
use alloc::{
    borrow::Cow,
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt;

const LEGACY_LABEL_CHARS: [char; 32] = [
    '€', '�', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '�', 'Ž', '�', '�', '‘', '’',
    '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '�', 'ž', 'Ÿ',
];

/// Encode display text for the original indexed font.
pub fn encode_legacy_label(text: &str) -> Vec<u8> {
    text.chars()
        .map(|ch| legacy_character(ch).unwrap_or(b'?'))
        .collect()
}

/// Lookup the original font code without discarding unsupported Unicode.
pub fn legacy_character(ch: char) -> Option<u8> {
    if let Some(index) = LEGACY_LABEL_CHARS
        .iter()
        .position(|&glyph| glyph == ch && glyph != '\u{fffd}')
    {
        Some(0x80 + index as u8)
    } else {
        u8::try_from(u32::from(ch)).ok()
    }
}

/// Preserve the indexed rendering path only when all text can use it.
pub fn try_encode_legacy_label(text: &str) -> Option<Vec<u8>> {
    text.chars().map(legacy_character).collect()
}

/// Decode a game label while retaining names that already contain valid UTF-8.
pub fn decode_label_bytes(bytes: &[u8]) -> Cow<'_, str> {
    if let Ok(utf8) = core::str::from_utf8(bytes) {
        return Cow::Borrowed(utf8);
    }
    Cow::Owned(
        bytes
            .iter()
            .map(|&byte| match byte {
                0x80..=0x9f => LEGACY_LABEL_CHARS[(byte - 0x80) as usize],
                _ => char::from(byte),
            })
            .collect(),
    )
}

const ENGLISH_HUD_LABELS: &str = include_str!("english.lang");
static DEFAULT_LANGUAGE: Language = Language {
    overrides: BTreeMap::new(),
};

#[derive(Default)]
pub struct Language {
    overrides: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidLanguage {
    pub line: usize,
}

impl fmt::Display for InvalidLanguage {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(
            &Language::english()
                .message("cli.invalid_catalog", &[("line", &self.line.to_string())]),
        )
    }
}
impl core::error::Error for InvalidLanguage {}

fn entry(line: &str) -> Option<(&str, &str)> {
    line.split_once('=')
        .map(|(key, value)| (key.trim(), value.trim()))
}

fn english(key: &str) -> Option<&'static str> {
    ENGLISH_HUD_LABELS
        .lines()
        .filter_map(entry)
        .find_map(|(id, text)| (id == key).then_some(text))
}

impl Language {
    pub fn english() -> &'static Self {
        &DEFAULT_LANGUAGE
    }

    pub fn from_source(source: &str) -> Result<Self, InvalidLanguage> {
        let mut output = Self::default();
        for (index, line) in source.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let error = InvalidLanguage { line: index + 1 };
            let (key, value) = entry(line).ok_or(error)?;
            if key.is_empty()
                || !key.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.')
                })
                || value.is_empty()
                || value.contains('\0')
                || output.overrides.insert(key.into(), value.into()).is_some()
            {
                return Err(error);
            }
        }
        Ok(output)
    }

    fn lookup(&self, key: &str) -> Option<&str> {
        self.overrides
            .get(key)
            .map(String::as_str)
            .or_else(|| english(key))
    }

    pub fn text(&self, key: &str) -> &str {
        self.lookup(key).unwrap_or_default()
    }

    pub fn message(&self, key: &str, values: &[(&str, &str)]) -> String {
        let mut text = String::new();
        let mut template = self.text(key);
        while let Some((before, after_open)) = template.split_once('{') {
            text.push_str(before);
            let Some((name, suffix)) = after_open.split_once('}') else {
                text.push('{');
                template = after_open;
                break;
            };
            if let Some((_, value)) = values.iter().find(|(id, _)| *id == name) {
                text.push_str(value);
            } else {
                text.push('{');
                text.push_str(name);
                text.push('}');
            }
            template = suffix;
        }
        text.push_str(template);
        text
    }

    pub fn display_weapon_label(&self, id: i32) -> Option<&str> {
        (1..=70).contains(&id).then_some(())?;
        self.lookup(&format!("weapon.{id}"))
    }
}

/// Default English label. Resource names must not depend on the selected locale.
pub fn display_weapon_label(id: i32) -> Option<&'static str> {
    (1..=70).contains(&id).then_some(())?;
    english(&format!("weapon.{id}"))
}
