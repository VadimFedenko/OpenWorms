// SPDX-License-Identifier: 0BSD
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    CutSequence,
    MissingCharacterMapping,
    MissingKeyValue,
    EmbeddedNulInValue,
    CrossesEntryElsewhere,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalizationError {
    Empty,
    AbsentBom,
    InvalidUtf8,
    ValueOutsideSupportedRange,
    UnterminatedField,
    UnknownEscape,
    InvalidOperator,
    UndocumentedLanguageConditional,
    UnexpectedEnd,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalizationFailure {
    pub error: LocalizationError,
    pub line: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: Vec<u8>,
    pub value: Vec<u8>,
    pub line: usize,
    pub quoted_text_fragments: usize,
}
impl Entry {
    fn pending() -> Self {
        Self {
            key: Vec::new(),
            value: Vec::new(),
            line: 0,
            quoted_text_fragments: 0,
        }
    }

    pub fn value(&self) -> &[u8] {
        ow_types::bytes_before_nul(&self.value)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalizationFile {
    pub name: Vec<u8>,
    pub entries: Vec<Entry>,
    pub language_notes: Vec<(Warning, usize)>,
}
impl LocalizationFile {
    pub fn value(&self, key: &[u8]) -> Option<&[u8]> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.key == key)
            .map(Entry::value)
    }
}

pub fn internal_character_code(cp: u16) -> u8 {
    const CYRILLIC_CHARSET: [u8; 64] = [
        b'A', 0x80, b'B', 0x81, 0x82, b'E', 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, b'M', b'H', b'O',
        0x89, b'P', b'C', b'T', 0x8a, 0x8b, b'X', 0x8c, 0x8d, 0x8e, 0x8f, 0x90, 0x91, 0x92, 0x93,
        0x94, 0x96, b'a', 0x97, 0x98, 0x99, 0x9a, b'e', 0x9b, 0x9c, 0x9d, 0x9e, 0xa2, 0xa5, 0xa6,
        0xa7, b'o', 0xa8, b'p', b'c', 0xa9, b'y', 0xaa, b'x', 0xab, 0xac, 0xad, 0xae, 0xaf, 0xb0,
        0xb1, 0xb2, 0xb3, 0xb4,
    ];
    match cp {
        0..=127 | 0xa0 | 0xa1 | 0xa3 | 0xbf..=255 => cp.to_le_bytes()[0],
        0x11e => 0xb9,
        0x11f => 0xba,
        0x130 => 0xbd,
        0x131 => 0xbe,
        0x150 => 0xb5,
        0x151 => 0xb6,
        0x15e => 0xbb,
        0x15f => 0xbc,
        0x170 => 0xb7,
        0x171 => 0xb8,
        0x401 => 0xcb,
        0x451 => 0xeb,
        0x410..=0x44f => CYRILLIC_CHARSET[usize::from(cp - 0x410)],
        _ => 0x7f,
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum LanguageParseState {
    BetweenLanguageTokens,
    Key,
    AfterLanguageValue,
    QuotedLanguageValue,
    Escape,
    LanguageConditional,
}

struct LanguageFileParser {
    file: LocalizationFile,
    state: LanguageParseState,
    line: usize,
    language_comment: bool,
    pending: Entry,
    initial_key_offset: usize,
    condition_start: usize,
    else_entry: Option<usize>,
}
impl LanguageFileParser {
    fn warning(&mut self, warning: Warning) {
        self.file.language_notes.push((warning, self.line));
    }
    fn start_key(&mut self, at: usize) {
        self.initial_key_offset = at;
        self.pending.line = self.line;
        self.state = LanguageParseState::Key;
    }
    fn finish_key(&mut self) {
        if self.pending.quoted_text_fragments == 0 {
            self.file
                .language_notes
                .push((Warning::MissingKeyValue, self.pending.line));
        }
        let entry = core::mem::replace(&mut self.pending, Entry::pending());
        self.file.entries.push(entry);
    }
    fn append(&mut self, code: u8, cp: u16) {
        if code == 0x7f && cp != 0x7f {
            self.warning(Warning::MissingCharacterMapping);
        }
        self.pending.value.push(code);
    }
    fn step(&mut self, bytes: &[u8], at: usize, cp: u16) -> Result<(), LocalizationError> {
        let b = internal_character_code(cp);
        if b == b'\n' {
            self.line += 1;
            self.language_comment = false;
        } else if self.language_comment {
            return Ok(());
        }
        let whitespace = is_language_whitespace(b);
        match self.state {
            LanguageParseState::BetweenLanguageTokens => {
                if b == b'#' {
                    self.language_comment = true;
                } else if !whitespace {
                    self.start_key(at);
                }
            }
            LanguageParseState::Key => {
                if whitespace {
                    self.pending.key =
                        ow_types::bytes_before_nul(&bytes[self.initial_key_offset..at]).to_vec();
                    self.state = LanguageParseState::AfterLanguageValue;
                }
            }
            LanguageParseState::AfterLanguageValue => match b {
                b'"' => {
                    self.pending.quoted_text_fragments += 1;
                    self.state = LanguageParseState::QuotedLanguageValue;
                }
                b'#' => self.language_comment = true,
                _ if !whitespace => {
                    self.finish_key();
                    self.start_key(at);
                }
                _ => {}
            },
            LanguageParseState::QuotedLanguageValue => match b {
                b'"' => self.state = LanguageParseState::AfterLanguageValue,
                b'\\' => self.state = LanguageParseState::Escape,
                b'\r' | b'\n' => return Err(LocalizationError::UnterminatedField),
                _ => {
                    self.append(b, cp);
                    if b == 0 {
                        self.warning(Warning::EmbeddedNulInValue);
                    }
                    if b == b','
                        && let Some(entry) = self.else_entry.take()
                    {
                        self.pending.value.push(0x1d);
                        if entry != self.file.entries.len() {
                            self.warning(Warning::CrossesEntryElsewhere);
                        }
                    }
                }
            },
            LanguageParseState::Escape => {
                self.state = LanguageParseState::QuotedLanguageValue;
                let escaped = match b {
                    b'"' | b'\\' => b,
                    b'n' => 10,
                    b'm' => 11,
                    b'_' => 0xa0,
                    b'1'..=b'9' => 0x11 + b - b'1',
                    b',' => 0x1a,
                    b':' => 0x1d,
                    b'}' => 0x1e,
                    b'I' => 0x1f,
                    b'{' => {
                        self.state = LanguageParseState::LanguageConditional;
                        self.else_entry = None;
                        self.condition_start = at + 1;
                        return Ok(());
                    }
                    _ => return Err(LocalizationError::UnknownEscape),
                };
                self.pending.value.push(escaped);
            }
            LanguageParseState::LanguageConditional => {
                if b.is_ascii_digit() || matches!(b, b'A'..=b'F') {
                    let op = &bytes[self.condition_start..at];
                    let token = match op {
                        b"<" | b">=" => 0x1b,
                        b"+" | b"-" => 0x1c,
                        _ => return Err(LocalizationError::UndocumentedLanguageConditional),
                    };
                    if matches!(op, b">=" | b"-") {
                        self.else_entry = Some(self.file.entries.len());
                    }
                    self.pending.value.extend_from_slice(&[token, b]);
                    self.state = LanguageParseState::QuotedLanguageValue;
                } else if !matches!(b, b'<' | b'>' | b'=' | b'+' | b'-') {
                    return Err(LocalizationError::InvalidOperator);
                }
            }
        }
        Ok(())
    }
}

fn is_language_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t'..=b'\r')
}

struct LocalizationPrefix<'a> {
    name: Vec<u8>,
    body: &'a str,
    body_offset: usize,
    line: usize,
    utf8_tail: Option<std::str::Utf8Error>,
}

fn read_localization_prefix(
    bytes: &[u8],
    mut unmapped_name_character: impl FnMut(),
) -> Result<LocalizationPrefix<'_>, LocalizationFailure> {
    if bytes.is_empty() {
        return Err(LocalizationFailure {
            error: LocalizationError::Empty,
            line: 0,
        });
    }
    // A name can be read even when the file has an invalid suffix.
    let decoded = std::str::from_utf8(bytes);
    let valid = match decoded {
        Ok(text) => text,
        Err(error) => std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap(),
    };
    let Some(text) = valid.strip_prefix('\u{feff}') else {
        let error = if valid.is_empty() {
            match decoded {
                Err(e) if e.error_len().is_some() => LocalizationError::InvalidUtf8,
                _ => LocalizationError::UnexpectedEnd,
            }
        } else {
            LocalizationError::AbsentBom
        };
        return Err(LocalizationFailure { error, line: 1 });
    };
    let utf8_tail = decoded.err();
    let mut name = Vec::new();
    for (offset, cp) in text.char_indices() {
        let code = u16::try_from(u32::from(cp)).map_err(|_| LocalizationFailure {
            error: LocalizationError::ValueOutsideSupportedRange,
            line: 1,
        })?;
        let byte = internal_character_code(code);
        if is_language_whitespace(byte) {
            let body_start = offset + cp.len_utf8();
            return Ok(LocalizationPrefix {
                name,
                body: &text[body_start..],
                body_offset: 3 + body_start,
                line: 1 + usize::from(byte == b'\n'),
                utf8_tail,
            });
        }
        if byte == 0x7f && code != 0x7f {
            unmapped_name_character();
        }
        name.push(byte);
    }
    let error = if utf8_tail.is_some_and(|error| error.error_len().is_some()) {
        LocalizationError::InvalidUtf8
    } else {
        LocalizationError::UnexpectedEnd
    };
    Err(LocalizationFailure { error, line: 1 })
}

pub fn decode_localization_file(bytes: &[u8]) -> Result<LocalizationFile, LocalizationFailure> {
    let mut language_notes = Vec::new();
    let prefix = read_localization_prefix(bytes, || {
        language_notes.push((Warning::MissingCharacterMapping, 1));
    })?;
    let mut parser = LanguageFileParser {
        file: LocalizationFile {
            name: prefix.name,
            entries: Vec::new(),
            language_notes,
        },
        state: LanguageParseState::BetweenLanguageTokens,
        line: prefix.line,
        language_comment: false,
        pending: Entry::pending(),
        initial_key_offset: 0,
        condition_start: 0,
        else_entry: None,
    };
    for (offset, cp) in prefix.body.char_indices() {
        let code = u16::try_from(u32::from(cp)).map_err(|_| LocalizationFailure {
            error: LocalizationError::ValueOutsideSupportedRange,
            line: parser.line,
        })?;
        parser
            .step(bytes, prefix.body_offset + offset + cp.len_utf8() - 1, code)
            .map_err(|error| LocalizationFailure {
                error,
                line: parser.line,
            })?;
    }
    if let Some(error) = prefix.utf8_tail {
        if error.error_len().is_some() {
            return Err(LocalizationFailure {
                error: LocalizationError::InvalidUtf8,
                line: parser.line,
            });
        }
        parser.warning(Warning::CutSequence);
    }
    if parser.state != LanguageParseState::AfterLanguageValue {
        return Err(LocalizationFailure {
            error: LocalizationError::UnexpectedEnd,
            line: parser.line,
        });
    }
    parser.finish_key();
    Ok(parser.file)
}

pub fn parse_localization_name(bytes: &[u8]) -> Vec<u8> {
    read_localization_prefix(&bytes[..bytes.len().min(256)], || {})
        .map_or_else(|_| Vec::new(), |prefix| prefix.name)
}

pub fn split_item_list(mut value: &[u8]) -> impl Iterator<Item = &[u8]> {
    while value.last() == Some(&0x1a) {
        value = &value[..value.len() - 1];
    }
    value.split(|&b| b == 0x1a)
}

pub fn decode_message_arguments(
    value: &[u8],
    args: &[&[u8]],
    vowels: &[u8],
    consonants: &[u8],
) -> Vec<u8> {
    let mut output = Vec::new();
    for &byte in value {
        match byte {
            0x11..=0x18 => output
                .extend_from_slice(args.get(usize::from(byte - 0x11)).copied().unwrap_or(b"?")),
            0x1f => match output.last() {
                Some(c) if vowels.contains(c) => {}
                Some(c) if consonants.contains(c) => output.push(b'i'),
                _ => output.push(b':'),
            },
            _ => output.push(byte),
        }
    }
    output
}
