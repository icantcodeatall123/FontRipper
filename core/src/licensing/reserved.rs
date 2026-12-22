//! Blocks export names that a base font's license or trademarks do not allow.

use super::Refusal;

/// Shorter names, such as "M+", would match inside almost any word.
const MIN_SUBSTRING_LENGTH: usize = 4;

/// Refuses a name that is malformed or that uses a name belonging to the base font.
///
/// Reserved Font Names match anywhere in the name. Family names and trademarks match only as whole words, because a
/// base such as "Inter" would otherwise block names like "Winter".
pub fn check_export_name(family: &str, style: &str, reserved: &[String], protected: &[String]) -> Result<(), Refusal> {
    for (label, value) in [("Family name", family), ("Style name", style)] {
        if !is_well_formed(value) {
            return Err(Refusal::new(
                "invalid_name",
                format!("{label} must start with a letter and use only A-Z, 0-9, and single spaces or hyphens."),
            ));
        }
    }
    let full_name = format!("{family} {style}");
    if let Some(name) = reserved.iter().find(|name| contains_reserved(&full_name, name)) {
        return Err(Refusal::new(
            "reserved_font_name",
            format!(
                "\"{name}\" is a Reserved Font Name of the base font. The Open Font License does not allow a modified \
                 version to use it. Choose another name."
            ),
        ));
    }
    if let Some(name) = protected.iter().find(|name| contains_words(&full_name, name)) {
        return Err(Refusal::new(
            "base_font_name",
            format!("\"{name}\" is the name or a trademark of the base font. Choose a name that does not include it."),
        ));
    }
    Ok(())
}

fn is_well_formed(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.split([' ', '-']).all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// Going through uppercase first makes "ß" and "SS" equal.
fn fold(text: &str) -> String {
    text.to_uppercase().to_lowercase()
}

fn squash(name: &str) -> String {
    fold(&name.chars().filter(|c| c.is_alphanumeric()).collect::<String>())
}

/// Splits at spaces and hyphens, between letters and digits, and where capitals start a new word: "MyHTMLFont2" becomes
/// "my", "html", "font", "2".
fn words(name: &str) -> Vec<String> {
    let letters: Vec<char> = name.chars().collect();
    let mut words: Vec<String> = Vec::new();
    for (index, &letter) in letters.iter().enumerate() {
        if !letter.is_ascii_alphanumeric() {
            continue;
        }
        let before = index.checked_sub(1).map_or(' ', |before| letters[before]);
        let next = letters.get(index + 1).copied().unwrap_or(' ');
        let starts = !before.is_ascii_alphanumeric()
            || before.is_ascii_digit() != letter.is_ascii_digit()
            || letter.is_ascii_uppercase() && (before.is_ascii_lowercase() || next.is_ascii_lowercase());
        match words.last_mut() {
            Some(word) if !starts => word.push(letter.to_ascii_lowercase()),
            _ => words.push(letter.to_ascii_lowercase().to_string()),
        }
    }
    words
}

fn contains_words(name: &str, protected: &str) -> bool {
    let (words, target) = (words(name), squash(protected));
    !target.is_empty()
        && (0..words.len()).any(|start| (start + 1..=words.len()).any(|end| words[start..end].concat() == target))
}

fn contains_reserved(name: &str, reserved: &str) -> bool {
    let target = squash(reserved);
    if target.chars().count() >= MIN_SUBSTRING_LENGTH {
        return squash(name).contains(&target);
    }
    fold(name).split_whitespace().any(|word| word == fold(reserved)) || contains_words(name, reserved)
}
