//! Runs Fontspector, the successor to FontBakery, on the output and on the unmodified base, and explains what the
//! edits introduced.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::LazyLock;

use fontspector_checkapi::{
    Context, FontspectorError, ProfileProvider, Registry, StatusCode, Testable, TestableCollection, TestableType,
};
use regex::Regex;

use super::explanations::explain;
use super::{Finding, Severity};

const SOURCE: &str = "Fontspector";
const EXCLUDED: [&str; 3] = [
    // Looks up the font's name on a website, and names should stay on this computer.
    "fontdata_namecheck",
    // Wants the upright font of the family beside every italic, and an export is a single font.
    "opentype/STAT/ital_axis",
    // Takes most of the time and only looks for crossing lines, which `check_outlines` measures more closely.
    "overlaps_bit",
];
const LONGEST_MESSAGE: usize = 240;

#[derive(Clone, Debug)]
struct Outcome {
    check: String,
    title: String,
    severity: StatusCode,
    code: String,
    message: String,
}

impl Outcome {
    fn failed(&self) -> bool {
        matches!(self.severity, StatusCode::Fail | StatusCode::Fatal)
    }
}

/// Failures that the base font already has are warnings. New ones are errors.
///
/// Fontspector reads the style from the file name, such as Family-BoldItalic.ttf.
pub(crate) fn check_with_fontspector(font: &[u8], filename: &str, unmodified_base: &[u8]) -> Vec<Finding> {
    let (outcomes, in_base) = rayon::join(|| run(font, filename), || run(unmodified_base, "Base-Regular.ttf"));
    match (outcomes, in_base) {
        (Ok(outcomes), Ok(in_base)) => compare(outcomes, &in_base),
        _ => {
            let detail = "Fontspector did not finish, so the font has not been fully checked.";
            vec![Finding::new(Severity::Error, "Checks did not finish", detail, SOURCE)]
        }
    }
}

fn run(font: &[u8], filename: &str) -> Result<Vec<Outcome>, FontspectorError> {
    // Every check reports only that it could not run on a damaged file, and that must not count as a pass.
    skrifa::FontRef::new(font)?;
    let mut registry = Registry::new();
    fontspector_profile_opentype::OpenType.register(&mut registry)?;
    fontspector_profile_universal::Universal.register(&mut registry)?;
    let missing = || FontspectorError::General("The profile is missing or empty.".into());
    let profile = registry.get_profile("universal").ok_or_else(missing)?;
    let files = TestableCollection::from_testables(vec![Testable::new_with_contents(filename, font.to_vec())], None);
    let files: Vec<TestableType> = files.collection_and_files().collect();
    let context = Context { skip_network: true, ..Default::default() };
    let excluded = EXCLUDED.map(String::from);
    let checks = profile.check_order(&[], &excluded, &registry, context, &HashMap::new(), &files);
    if checks.is_empty() {
        return Err(missing());
    }

    let mut outcomes = Vec::new();
    for (section, file, check, context) in &checks {
        let outcome = |severity, code: Option<String>, message: Option<String>| Outcome {
            check: check.id.to_string(),
            title: check.title.to_string(),
            severity,
            code: code.unwrap_or_default(),
            message: message.unwrap_or_default(),
        };
        // An unusual font can make a check panic, and the other checks still count.
        match catch_unwind(AssertUnwindSafe(|| check.run(file, context, Some(section)))) {
            Ok(Some(result)) => {
                let problems = result.subresults.into_iter().filter(|status| status.severity >= StatusCode::Warn);
                outcomes.extend(problems.map(|status| outcome(status.severity, status.code, status.message)));
            }
            Ok(None) => {}
            Err(_) => outcomes.push(outcome(StatusCode::Error, None, None)),
        }
    }
    Ok(outcomes)
}

fn compare(outcomes: Vec<Outcome>, base: &[Outcome]) -> Vec<Finding> {
    let key = |outcome: &Outcome| (outcome.check.clone(), outcome.code.clone(), outcome.failed());
    let in_base: BTreeSet<_> = base.iter().map(key).collect();
    // A check can report every glyph separately, and each problem needs mentioning only once.
    let mut first: BTreeMap<_, Outcome> = BTreeMap::new();
    for outcome in outcomes {
        first.entry(key(&outcome)).or_insert(outcome);
    }
    let mut findings: Vec<Finding> = Vec::new();
    for (key, outcome) in &first {
        let finding = describe(outcome, in_base.contains(key));
        if !findings.contains(&finding) {
            findings.push(finding);
        }
    }
    findings
}

fn describe(outcome: &Outcome, inherited: bool) -> Finding {
    let known = explain(&outcome.check);
    let title = known.map_or(outcome.title.trim_end_matches(['.', '?']), |(title, _)| title);
    if outcome.severity == StatusCode::Error {
        let detail = "Fontspector could not run this check on this font.";
        return Finding::new(Severity::Warning, title, detail, SOURCE);
    }
    let message = plain(&outcome.message);
    let is_new_failure = outcome.failed() && !inherited;
    let detail = match known {
        Some((_, detail)) if is_new_failure => format!("{detail} Fontspector says: {message}"),
        Some((_, detail)) => detail.into(),
        None => message,
    };
    let finding = Finding::new(if is_new_failure { Severity::Error } else { Severity::Warning }, title, detail, SOURCE);
    if inherited { finding.inherited() } else { finding }
}

/// Removes formatting and shortens long lists of glyphs.
fn plain(text: &str) -> String {
    static FORMATTING: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"[*`]|\s+").ok());
    let spaced = |found: &regex::Captures| if found[0].trim().is_empty() { " " } else { "" }.to_string();
    let text = FORMATTING.as_ref().map_or(text.into(), |pattern| pattern.replace_all(text, spaced));
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some((end, _)) = text.char_indices().nth(LONGEST_MESSAGE) else {
        return text;
    };
    let cut = &text[..end];
    format!("{}…", cut.rsplit_once(' ').map_or(cut, |(start, _)| start))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcomes(severities: &[StatusCode]) -> Vec<Outcome> {
        let outcome = |(index, &severity): (usize, &StatusCode)| Outcome {
            check: "some_check".into(),
            title: format!("Check {index}."),
            severity,
            code: format!("code-{index}"),
            message: "Message".into(),
        };
        severities.iter().enumerate().map(outcome).collect()
    }

    #[test]
    fn new_failures_block_and_inherited_ones_do_not() {
        use StatusCode::{Error, Fail, Warn};
        let passed = |index: &usize| [1, 2, 3].contains(index);
        let base = outcomes(&[Fail, Fail, Warn, Error, Warn, Warn]).into_iter().enumerate();
        let base: Vec<Outcome> = base.filter(|(index, _)| !passed(index)).map(|(_, outcome)| outcome).collect();
        let findings = compare(outcomes(&[Fail, Fail, Warn, Error, Warn, Fail]), &base);
        let kinds: Vec<(Severity, bool)> = findings.iter().map(|finding| (finding.severity, finding.in_base)).collect();
        let (error, warning) = (Severity::Error, Severity::Warning);
        assert_eq!(
            kinds,
            [(warning, true), (error, false), (warning, false), (warning, false), (warning, true), (error, false)]
        );
    }

    #[test]
    fn a_problem_repeated_for_every_glyph_is_listed_once() {
        let repeated = [outcomes(&[StatusCode::Fail]), outcomes(&[StatusCode::Fail])].concat();
        assert_eq!(compare(repeated, &[]).len(), 1);
    }

    #[test]
    fn a_file_that_is_not_a_font_never_passes() {
        let findings = check_with_fontspector(b"not a font", "A-Regular.ttf", b"not a font");
        assert!(findings.iter().any(|finding| finding.severity == Severity::Error), "{findings:?}");
    }

    #[test]
    fn long_messages_are_cut_at_a_word() {
        assert_eq!(plain("Some  **bold**\n* `code`"), "Some bold code");
        let long = plain(&"glyph ".repeat(100));
        assert!(long.ends_with("glyph…") && long.chars().count() <= LONGEST_MESSAGE + 1);
    }
}
