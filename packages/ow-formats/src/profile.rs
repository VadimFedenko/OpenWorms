// SPDX-License-Identifier: 0BSD
use crate::{FormatError, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key<'a> {
    pub name: &'a [u8],
    pub value: &'a [u8],
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section<'a> {
    pub name: &'a [u8],
    pub line: usize,
    pub keys: Vec<Key<'a>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerProfile<'a> {
    pub sections: Vec<Section<'a>>,
}

fn trim_trailing_data(mut input: &[u8]) -> &[u8] {
    while input.last().is_some_and(|&b| b <= 32) {
        input = &input[..input.len() - 1];
    }
    input
}
fn trim(input: &[u8]) -> &[u8] {
    let start = input.iter().position(|&b| b > 32).unwrap_or(input.len());
    trim_trailing_data(&input[start..])
}

fn physical_lines(mut bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        if bytes.is_empty() {
            return None;
        }
        let end = bytes
            .iter()
            .position(|b| matches!(b, b'\r' | b'\n'))
            .unwrap_or(bytes.len());
        let (line, ending) = bytes.split_at(end);
        bytes = match ending {
            [b'\r', b'\n', rest @ ..] | [_, rest @ ..] => rest,
            [] => &[],
        };
        Some(line)
    })
}

impl<'a> Section<'a> {
    pub fn value(&self, name: &[u8]) -> Option<&'a [u8]> {
        let name = trim(name);
        self.keys
            .iter()
            .find(|key| key.name.eq_ignore_ascii_case(name))
            .map(|key| key.value)
    }
}

impl<'a> PlayerProfile<'a> {
    pub fn parse(input: &'a [u8]) -> Result<Self> {
        if input.starts_with(b"\xff\xfe") {
            return Err(FormatError {
                offset: 0,
                reason: "UTF-16 profile",
            });
        }
        let mut profile = Self::default();
        for (index, raw) in physical_lines(input).enumerate() {
            let number = index + 1;
            match trim(raw) {
                [] | [b';', ..] => {}
                [b'[', name @ ..] => {
                    let name = name.split(|&b| b == b']').next().unwrap_or_default();
                    profile.sections.push(Section {
                        name: trim(name),
                        line: number,
                        keys: Vec::new(),
                    });
                }
                line => {
                    if let Some(section) = profile.sections.last_mut()
                        && let Some(at) = line.iter().position(|&b| b == b'=')
                    {
                        section.keys.push(Key {
                            name: trim_trailing_data(&line[..at]),
                            value: trim(&line[at + 1..]),
                            line: number,
                        });
                    }
                }
            }
        }
        Ok(profile)
    }

    pub fn locate_resource_section(&self, name: &[u8]) -> Option<&Section<'a>> {
        let name = trim(name);
        self.sections
            .iter()
            .find(|section| section.name.eq_ignore_ascii_case(name))
    }

    pub fn value(&self, section: &[u8], key: &[u8]) -> Option<&'a [u8]> {
        self.locate_resource_section(section)?.value(key)
    }

    pub fn parse_string_value<'b>(
        &'b self,
        section: &[u8],
        key: &[u8],
        fallback: &'b [u8],
        buffer: usize,
    ) -> &'b [u8] {
        let text = match self.value(section, key) {
            Some(text)
                if text.len() >= 2
                    && matches!(text[0], b'"' | b'\'')
                    && text.first() == text.last() =>
            {
                &text[1..text.len() - 1]
            }
            Some(text) => text,
            None => trim_trailing_data(fallback),
        };
        &text[..text.len().min(buffer.saturating_sub(1))]
    }

    pub fn parse_integer_value(&self, section: &[u8], key: &[u8], fallback: i32) -> u32 {
        let text = self.parse_string_value(section, key, b"", 256);
        if text.is_empty() {
            fallback.cast_unsigned()
        } else {
            parse_integer(text)
        }
    }
}

pub fn parse_integer(input: &[u8]) -> u32 {
    let input = ow_types::bytes_before_nul(input);
    let at = input
        .iter()
        .position(|&b| b.cast_signed() > 32)
        .unwrap_or(input.len());
    let (negative, mut digits) = match &input[at..] {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        rest => (false, rest),
    };
    let base = match digits {
        [b'0', b'x', ..] => 16,
        [b'0', b'b', ..] => 2,
        [b'0', b'o', ..] => 8,
        _ => 10,
    };
    if base != 10 {
        digits = &digits[2..];
    }
    let mut value = 0u32;
    for &byte in digits {
        let Some(digit) = char::from(byte).to_digit(base) else {
            break;
        };
        value = value.wrapping_mul(base).wrapping_add(digit);
    }
    if negative {
        value.wrapping_neg()
    } else {
        value
    }
}
