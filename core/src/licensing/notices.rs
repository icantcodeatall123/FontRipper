//! Reads license declarations and reserved names from font metadata and license files.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::names::{LICENSE, LICENSE_URL, Names};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum License {
    #[serde(rename = "OFL-1.1")]
    Ofl,
    #[serde(rename = "Apache-2.0")]
    Apache,
    #[serde(rename = "other")]
    Other,
}

impl std::fmt::Display for License {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ofl => "OFL-1.1",
            Self::Apache => "Apache-2.0",
            Self::Other => "other",
        })
    }
}

const OPEN: [License; 2] = [License::Ofl, License::Apache];

macro_rules! pattern {
    ($name:ident, $pattern:literal) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).expect("the pattern is valid"));
    };
}

pattern!(OFL_TEXT, r"(?i)\bSIL\s+Open\s+Font\s+License\b");
pattern!(APACHE_TEXT, r"(?i)\bApache\s+License,?\s+(Version\s+)?2\.0\b");
pattern!(OFL_URL, r"(?i)^https?://(scripts\.sil\.org/OFL|(www\.)?openfontlicense\.org)\b");
pattern!(APACHE_URL, r"(?i)^https?://(www\.)?apache\.org/licenses/LICENSE-2\.0\b");
pattern!(OFL_HEADING, r"SIL\s+OPEN\s+FONT\s+LICENSE\s+Version\s+1\.1");
pattern!(APACHE_HEADING, r"Apache\s+License\s+Version\s+2\.0");
pattern!(NEGATED, r"(?i)\b(not|never|no longer)\b[^.]{0,60}\b(Open\s+Font|Apache)\s+License\b");

fn only(found: impl Fn(License) -> bool) -> Option<License> {
    let mut found = OPEN.into_iter().filter(|&license| found(license));
    found.next().filter(|_| found.next().is_none())
}

pub fn license_of_file(text: &str) -> License {
    let headed = |license| match license {
        License::Ofl => OFL_HEADING.is_match(text),
        License::Apache => APACHE_HEADING.is_match(text),
        License::Other => false,
    };
    only(headed).unwrap_or(License::Other)
}

/// The open license that name IDs 13 and 14 declare, or `None` if they are silent or contradict each other.
pub fn declared_license(names: &Names) -> Option<License> {
    let (texts, urls) = (names.every(LICENSE), names.every(LICENSE_URL));
    let named = |license, text: &str| match license {
        License::Ofl => OFL_TEXT.is_match(text),
        License::Apache => APACHE_TEXT.is_match(text),
        License::Other => false,
    };
    let linked = |license, url: &str| match license {
        License::Ofl => OFL_URL.is_match(url),
        License::Apache => APACHE_URL.is_match(url),
        License::Other => false,
    };
    if texts.iter().any(|text| NEGATED.is_match(text)) {
        return None;
    }
    // A license text that names no open license outranks an open license URL: foundries can link to a license page
    // while shipping proprietary terms in ID 13.
    if texts.first().is_some_and(|text| !OPEN.iter().any(|&license| named(license, text))) {
        return None;
    }
    only(|license| texts.iter().any(|text| named(license, text)) || urls.iter().any(|url| linked(license, url)))
}

// "with" separates a declaration from the OFL body, which only says "the Reserved Font Name(s)".
pattern!(CLAUSE_START, r"(?i)\bwith\s+(?:the\s+)?Reserved\s+Font\s+Names?\s*:?\s*");
pattern!(CLAUSE_END, r"(?im)This\s+Font\s+Software|All\s+Rights\s+Reserved|^\s*Copyright|\n\s*\n|\z");
pattern!(QUOTED, r#""([^"]+)"|“([^”]+)”|‘([^’]+)’|'([^']+)'"#);
pattern!(LIST, r"(?i),|\band\b");

pub fn reserved_font_names<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut names = Vec::new();
    for text in texts {
        let mut at = 0;
        while let Some(start) = CLAUSE_START.find_at(text, at) {
            let Some(first) = text[start.end()..].chars().next() else {
                break;
            };
            let end = CLAUSE_END.find_at(text, start.end() + first.len_utf8()).map_or(text.len(), |end| end.start());
            let clause = &text[start.end()..end];
            let quoted = quoted(clause);
            if quoted.is_empty() {
                let sentence = clause.split(['.', ';', '\n']).next().unwrap_or_default();
                names.extend(LIST.split(sentence));
            } else {
                names.extend(quoted);
            }
            at = end;
        }
    }
    distinct(names, &[' ', '.', ','])
}

fn quoted(clause: &str) -> Vec<&str> {
    let in_word = |c: char| c.is_alphanumeric() || c == '_';
    let (mut found, mut at) = (Vec::new(), 0);
    while let Some(groups) = QUOTED.captures_at(clause, at) {
        let (Some(whole), Some(inside)) = (groups.get(0), groups.iter().skip(1).flatten().next()) else {
            break;
        };
        let before = clause[..whole.start()].chars().next_back();
        let after = clause[whole.end()..].chars().next();
        // An apostrophe, as in "foundry's", is not an opening quote.
        if groups.get(4).is_some() && (before.is_some_and(in_word) || after.is_some_and(in_word)) {
            at = whole.start() + 1;
        } else {
            found.push(inside.as_str());
            at = whole.end();
        }
    }
    found
}

pattern!(TRADEMARK_CLAIM, r#"(?i)^\s*["“]?(.+?)["”]?\s+(?:is|are)\s+(?:an?\s+)?(?:registered\s+)?trademarks?\b"#);
pattern!(SENTENCE_END, r"[.;](\s+)|\n");

pub fn trademark_names<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut names = Vec::new();
    for text in texts {
        let mut start = 0;
        let ends = SENTENCE_END.captures_iter(text).filter_map(|groups| {
            let gap = groups.get(1).or_else(|| groups.get(0))?;
            Some((gap.start(), gap.end()))
        });
        for (end, next) in ends.chain([(text.len(), text.len())]) {
            if let Some(owned) = TRADEMARK_CLAIM.captures(&text[start..end]).and_then(|groups| groups.get(1)) {
                names.extend(LIST.split(owned.as_str()));
            }
            start = next;
        }
    }
    distinct(names, &[' ', '"', '“', '”', '.', ',', '®', '™'])
}

fn distinct(names: Vec<&str>, surrounding: &[char]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for name in names.into_iter().map(|name| name.trim_matches(surrounding)) {
        if !name.is_empty() && !kept.iter().any(|known| known == name) {
            kept.push(name.to_owned());
        }
    }
    kept
}
