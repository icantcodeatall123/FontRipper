//! Reads and writes the table that holds a font's names, copyright notice, and license.

use write_fonts::read::tables::name::MacRomanMapping;
use write_fonts::read::{FontRef, ReadError, TableProvider};

use crate::error::{FontError, Result, optional};

pub const COPYRIGHT: u16 = 0;
pub const TRADEMARK: u16 = 7;
pub const LICENSE: u16 = 13;
pub const LICENSE_URL: u16 = 14;
/// IDs below this have fixed meanings. IDs from here up hold labels that other tables refer to.
pub const FIRST_LABEL: u16 = 256;

pub const WINDOWS: u16 = 3;
const MAC: u16 = 1;
/// The Windows text comes first, because old Mac copies often have line breaks or symbols that did not convert well.
const ENGLISH: [(u16, u16); 2] = [(WINDOWS, 0x409), (MAC, 0)];

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Record {
    pub platform: u16,
    pub encoding: u16,
    pub language: u16,
    pub id: u16,
    /// Kept as stored, so copyright and license notices keep their exact bytes.
    pub bytes: Vec<u8>,
}

impl Record {
    fn text(&self) -> String {
        match (self.platform, self.encoding) {
            (0, _) | (WINDOWS, 0 | 1 | 10) => {
                let units: Vec<u16> = self.bytes.as_chunks().0.iter().map(|pair| u16::from_be_bytes(*pair)).collect();
                String::from_utf16_lossy(&units)
            }
            (MAC, 0) => self.bytes.iter().map(|&byte| MacRomanMapping.decode(byte)).collect(),
            // The remaining encodings are old ones for Asian scripts, and all of them contain ASCII.
            _ => String::from_utf8_lossy(&self.bytes).into_owned(),
        }
    }
}

/// The name of every glyph. Fonts can leave these out, so the missing ones get a number.
pub fn glyph_names(font: &FontRef) -> Result<Vec<String>> {
    let mut names: Vec<String> = (0..font.maxp()?.num_glyphs()).map(|glyph| format!("glyph{glyph:05}")).collect();
    if let Some(post) = optional(font.post())? {
        for (glyph, name) in post.glyph_names() {
            if let Some(entry) = names.get_mut(glyph.to_u32() as usize) {
                *entry = name.to_owned();
            }
        }
    }
    Ok(names)
}

/// The name without the suffixes that mark alternates, such as `a` for `a.ss01`.
pub fn stem_of(name: &str) -> &str {
    name.split_once('.').map_or(name, |(stem, _)| stem)
}

pub struct Names {
    pub records: Vec<Record>,
    /// Records refer to these by position, for languages that have no number of their own.
    language_tags: Vec<Vec<u8>>,
}

impl Names {
    pub fn read(font: &FontRef) -> Result<Self> {
        let name = font.name()?;
        let storage = name.string_data();
        let slice = |start: u32, length: u16| {
            let start = start as usize;
            storage.as_bytes().get(start..start + usize::from(length)).map(<[u8]>::to_vec).ok_or(ReadError::OutOfBounds)
        };
        let records = name.name_record().iter().map(|record| {
            Ok(Record {
                platform: record.platform_id(),
                encoding: record.encoding_id(),
                language: record.language_id(),
                id: record.name_id().to_u16(),
                bytes: slice(record.string_offset().to_u32(), record.length())?,
            })
        });
        let tags = name.lang_tag_record().unwrap_or_default().iter();
        Ok(Self {
            records: records.collect::<Result<_>>()?,
            language_tags: tags
                .map(|tag| slice(tag.lang_tag_offset().to_u32(), tag.length()))
                .collect::<std::result::Result<_, _>>()?,
        })
    }

    /// The English text for an ID if there is any, and otherwise the last one listed.
    pub fn best(&self, id: u16) -> Option<String> {
        let matching = || self.records.iter().filter(|record| record.id == id && !record.bytes.is_empty());
        let english =
            ENGLISH.iter().find_map(|&english| matching().find(|record| (record.platform, record.language) == english));
        english.or_else(|| matching().next_back()).map(Record::text).filter(|text| !text.is_empty())
    }

    /// The different texts stored for an ID, with the best one first.
    pub fn every(&self, id: u16) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let all = self.records.iter().filter(|record| record.id == id).map(Record::text);
        for text in self.best(id).into_iter().chain(all) {
            let text = text.trim();
            if !text.is_empty() && !found.iter().any(|known| known == text) {
                found.push(text.to_owned());
            }
        }
        found
    }

    pub fn family(&self) -> Option<String> {
        let (wws, typographic, basic) = (21, 16, 1);
        [wws, typographic, basic].into_iter().find_map(|id| self.best(id))
    }

    /// Adds or replaces the English Windows record, which every current system reads.
    pub fn set(&mut self, id: u16, text: &str) {
        let (encoding, language) = (1, 0x409);
        let same = |record: &Record| {
            (record.platform, record.encoding, record.language, record.id) == (WINDOWS, encoding, language, id)
        };
        self.records.retain(|record| !same(record));
        let bytes = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        self.records.push(Record { platform: WINDOWS, encoding, language, id, bytes });
    }

    pub fn write(mut self) -> Result<Vec<u8>> {
        // The format requires this order.
        self.records.sort();
        let mut storage: Vec<u8> = Vec::new();
        let narrow = |value| u16::try_from(value).map_err(|_| FontError::Unwritable("the names are too long".into()));
        let mut store = |bytes: &[u8]| -> Result<[u16; 2]> {
            let at = match storage.windows(bytes.len().max(1)).position(|window| window == bytes) {
                Some(at) => at,
                None => {
                    storage.extend(bytes);
                    storage.len() - bytes.len()
                }
            };
            Ok([narrow(bytes.len())?, narrow(at)?])
        };

        let mut entries: Vec<u16> = Vec::new();
        for record in &self.records {
            entries.extend([record.platform, record.encoding, record.language, record.id]);
            entries.extend(store(&record.bytes)?);
        }
        let version = u16::from(!self.language_tags.is_empty());
        if version == 1 {
            entries.push(self.language_tags.len() as u16);
            for tag in &self.language_tags {
                entries.extend(store(tag)?);
            }
        }
        let header = [version, narrow(self.records.len())?, narrow(6 + 2 * entries.len())?];
        Ok(header.into_iter().chain(entries).flat_map(u16::to_be_bytes).chain(storage).collect())
    }
}
