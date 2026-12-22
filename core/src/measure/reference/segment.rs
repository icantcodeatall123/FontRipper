//! Matches marks on the page to the text the user typed.

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use super::page::{Mark, Page};
use super::typical_width;

const FLAT_BOTTOM: &str = "AEFHIKLMNPRTXZfhiklmnrxz";
/// Cedilla, ogonek, horn, and slash touch their letter instead of being a part of their own.
const ATTACHED_ACCENTS: [char; 4] = ['\u{327}', '\u{328}', '\u{31b}', '\u{338}'];
const DIAERESIS: char = '\u{308}';
const MAX_PARTS: usize = 4;
const MAX_JOINED: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    /// The character these marks show. Empty if unknown, longer than one if letters touch.
    pub text: String,
    pub marks: Vec<u32>,
    pub line: usize,
}

impl Segment {
    pub fn letter(&self) -> Option<char> {
        single(&self.text).filter(char::is_ascii_alphabetic)
    }

    pub fn sits_on_the_baseline(&self) -> bool {
        self.letter().is_some_and(|letter| FLAT_BOTTOM.contains(letter))
    }
}

fn single(text: &str) -> Option<char> {
    let mut characters = text.chars();
    characters.next().filter(|_| characters.next().is_none())
}

fn expected_parts(character: char) -> usize {
    let mut decomposed = character.nfd();
    let base = decomposed.next().unwrap_or(character);
    let accents: Vec<char> = decomposed.collect();
    let parts = match base {
        // An accent replaces the dot.
        'i' | 'j' if !accents.is_empty() => 1,
        '%' | '…' => 3,
        'i' | 'j' | '!' | '?' | ':' | ';' | '=' | '"' => 2,
        _ => 1,
    };
    let accent = |accent: &char| match *accent {
        DIAERESIS => 2,
        accent => usize::from(!ATTACHED_ACCENTS.contains(&accent)),
    };
    parts + accents.iter().map(accent).sum::<usize>()
}

/// Rough top and bottom of a letter, with the baseline at 0 and cap height at 1.
fn extent(character: char) -> Option<(f64, f64)> {
    Some(match character {
        'A'..='Z' => (1.0, 0.0),
        'i' => (1.0, 0.0),
        'j' => (1.0, -0.28),
        't' => (0.92, 0.0),
        'b' | 'd' | 'f' | 'h' | 'k' | 'l' => (1.05, 0.0),
        'g' | 'p' | 'q' | 'y' => (0.72, -0.28),
        'a'..='z' => (0.72, 0.0),
        _ if character.is_numeric() => (1.0, 0.0),
        _ => return None,
    })
}

fn text_extent(text: &[char]) -> Option<(f64, f64)> {
    let extents = text.iter().filter_map(|&character| extent(character));
    extents.reduce(|all, next| (all.0.max(next.0), all.1.min(next.1)))
}

fn split_lines(marks: &[Mark], count: usize) -> Vec<Vec<Mark>> {
    let tallest = marks.iter().map(Mark::height).max().unwrap_or(0);
    let is_letter = |mark: &Mark| mark.height() as f64 >= 0.4 * tallest as f64;
    let (mut letters, small): (Vec<Mark>, Vec<Mark>) = marks.iter().partition(|mark| is_letter(mark));
    if count <= 1 || letters.len() < count {
        return vec![marks.to_vec()];
    }
    letters.sort_by_key(|mark| mark.y0 + mark.y1);
    let height = |mark: &Mark| mark.y0 + mark.y1;
    let mut gaps: Vec<(usize, usize)> =
        letters.windows(2).enumerate().map(|(index, pair)| (height(&pair[1]) - height(&pair[0]), index + 1)).collect();
    gaps.sort_by(|a, b| b.cmp(a));
    let mut cuts: Vec<usize> = gaps[..count - 1].iter().map(|&(_, index)| index).collect();
    cuts.sort_unstable();
    let ends = cuts.iter().copied().chain([letters.len()]);
    let starts = [0].into_iter().chain(cuts.iter().copied());
    let mut lines: Vec<Vec<Mark>> = starts.zip(ends).map(|(start, end)| letters[start..end].to_vec()).collect();

    let reach = |line: &Vec<Mark>| {
        let top = line.iter().map(|mark| mark.y0).min().unwrap_or(0);
        (top as f64, line.iter().map(|mark| mark.y1).max().unwrap_or(0) as f64)
    };
    let extents: Vec<(f64, f64)> = lines.iter().map(reach).collect();
    for mark in small {
        let middle = (mark.y0 + mark.y1) as f64 / 2.0;
        let distance = |line: usize| (extents[line].0 - middle).max(middle - extents[line].1).max(0.0);
        if let Some(nearest) = (0..lines.len()).min_by(|&a, &b| distance(a).total_cmp(&distance(b))) {
            lines[nearest].push(mark);
        }
    }
    lines
}

fn top(marks: &[Mark]) -> f64 {
    marks.iter().map(|mark| mark.y0).min().unwrap_or(0) as f64
}

fn bottom(marks: &[Mark]) -> f64 {
    marks.iter().map(|mark| mark.y1).max().unwrap_or(0) as f64
}

/// How badly a group of marks suits the characters it may show.
struct Fit {
    top: f64,
    whole: Option<(f64, f64)>,
    /// Pixels per cap height.
    scale: f64,
    /// Pixels per average letter width.
    width_unit: Option<f64>,
}

impl Fit {
    fn new(characters: &[char], marks: &[Mark]) -> Self {
        let whole = text_extent(characters);
        let expected: f64 = characters.iter().filter_map(|&character| typical_width(character)).sum();
        let drawn: usize = marks.iter().map(Mark::width).sum();
        Self {
            top: top(marks),
            whole,
            scale: whole.map_or(1.0, |whole| (bottom(marks) - top(marks)) / (whole.0 - whole.1)),
            width_unit: (expected > 0.0).then(|| drawn as f64 / expected),
        }
    }

    fn cost(&self, text: &[char], group: &[Mark]) -> f64 {
        self.wrong_height(text, group) + self.wrong_width(text, group)
    }

    fn wrong_height(&self, text: &[char], group: &[Mark]) -> f64 {
        let (Some(extent), Some(whole)) = (text_extent(text), self.whole) else {
            return 0.0;
        };
        let expected = |edge: f64| self.top + (whole.0 - edge) * self.scale;
        ((top(group) - expected(extent.0)).abs() + (bottom(group) - expected(extent.1)).abs()) / self.scale
    }

    fn wrong_width(&self, text: &[char], group: &[Mark]) -> f64 {
        // Only a hint, because designs differ. It decides which letters are the ones that touch.
        let expected = text.iter().map(|&character| typical_width(character)).sum::<Option<f64>>();
        let (Some(expected), Some(unit)) = (expected, self.width_unit) else {
            return 0.0;
        };
        let left = group.iter().map(|mark| mark.x0).min().unwrap_or(0);
        let right = group.iter().map(|mark| mark.x1).max().unwrap_or(0);
        (0.4 * ((right - left) as f64 / (unit * expected)).ln().abs()).min(0.6)
    }
}

fn scattered(character: char, group: &[Mark]) -> f64 {
    if ['"', '%', '…'].contains(&character) {
        return 0.0;
    }
    // Dots and accents sit above or below their letter. Marks side by side are more likely two letters.
    let shared_right = group.iter().map(|mark| mark.x1).min();
    let shared_left = group.iter().map(|mark| mark.x0).max();
    if shared_right < shared_left { 1.0 } else { 0.0 }
}

/// The lowest cost of pairing the first characters with the first marks, and the pairing that it extends.
type Step = (f64, Option<(usize, usize)>);

/// The cheapest way to pair characters with marks in reading order.
fn align(characters: &[char], mut marks: Vec<Mark>, line: usize) -> Vec<Segment> {
    marks.sort_by_key(|mark| mark.x0 + mark.x1);
    let fit = Fit::new(characters, &marks);
    let (rows, columns) = (characters.len(), marks.len());
    let mut best: Vec<Vec<Step>> = vec![vec![(f64::INFINITY, None); columns + 1]; rows + 1];
    best[0][0].0 = 0.0;
    let offer = |best: &mut [Vec<Step>], to: (usize, usize), cost: f64, from| {
        if cost < best[to.0][to.1].0 {
            best[to.0][to.1] = (cost, Some(from));
        }
    };

    // The costs only need the right order: a plain match is free, touching letters beat dropping one, and an unexplained
    // mark or character is the last resort.
    for i in 0..=rows {
        for j in 0..=columns {
            let cost = best[i][j].0;
            if cost.is_infinite() {
                continue;
            }
            if i < rows {
                offer(&mut best, (i + 1, j), cost + 1.5, (i, j));
                for count in 1..=MAX_PARTS.min(columns - j) {
                    let (character, group) = (characters[i], &marks[j..j + count]);
                    let parts = count.abs_diff(expected_parts(character)) as f64;
                    let wrong = parts + fit.cost(&[character], group) + scattered(character, group);
                    offer(&mut best, (i + 1, j + count), cost + wrong, (i, j));
                }
            }
            if j < columns {
                offer(&mut best, (i, j + 1), cost + 1.4, (i, j));
                for count in 2..=MAX_JOINED.min(rows - i) {
                    let wrong = 0.9 * (count - 1) as f64 + fit.cost(&characters[i..i + count], &marks[j..=j]);
                    offer(&mut best, (i + count, j + 1), cost + wrong, (i, j));
                }
            }
        }
    }

    let mut segments = Vec::new();
    let mut end = (rows, columns);
    while let Some(start) = best[end.0][end.1].1 {
        if start.1 < end.1 {
            segments.push(Segment {
                text: characters[start.0..end.0].iter().collect(),
                marks: marks[start.1..end.1].iter().map(|mark| mark.id).collect(),
                line,
            });
        }
        end = start;
    }
    segments.reverse();
    segments
}

/// Segments in reading order, and warnings about anything that did not match.
pub fn segment(page: &Page, text: &str) -> (Vec<Segment>, Vec<String>) {
    let is_break = |c: char| matches!(c, '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}');
    let characters = |line: &str| line.chars().filter(|c| !c.is_whitespace()).collect::<Vec<char>>();
    let mut lines: Vec<Vec<char>> = text.split(is_break).map(characters).filter(|line| !line.is_empty()).collect();
    let marks: Vec<Mark> = page.marks.values().copied().collect();
    let rows = split_lines(&marks, lines.len());
    let mut warnings = Vec::new();
    if rows.len() != lines.len() {
        warnings.push("The image seems to have fewer lines than the text.".into());
        lines = vec![lines.concat()];
    }
    let aligned = lines.iter().zip(rows).enumerate().flat_map(|(index, (line, row))| align(line, row, index));
    let segments: Vec<Segment> = aligned.collect();

    let plural = |count: usize| if count == 1 { "" } else { "s" };
    let unknown = segments.iter().filter(|segment| segment.text.is_empty()).count();
    if unknown > 0 {
        warnings.push(format!("{unknown} mark{} could not be matched to a letter.", plural(unknown)));
    }
    let shown: usize = segments.iter().map(|segment| segment.text.chars().count()).sum();
    let missing = lines.iter().map(Vec::len).sum::<usize>() - shown;
    if missing > 0 {
        warnings.push(format!("{missing} typed character{} could not be found in the image.", plural(missing)));
    }
    let listed = |wanted: &dyn Fn(&Segment) -> bool| {
        segments.iter().filter(|segment| wanted(segment)).map(|segment| segment.text.as_str()).collect::<Vec<_>>()
    };
    let odd = listed(&|segment| {
        single(&segment.text).is_some_and(|character| segment.marks.len() != expected_parts(character))
    });
    if !odd.is_empty() {
        let odd = odd.join(", ");
        warnings.push(format!("These letters have an unusual number of parts, so check their boxes: {odd}."));
    }
    let touching = listed(&|segment| segment.text.chars().count() > 1);
    if !touching.is_empty() {
        warnings.push(format!("These letters touch, so they are not measured: {}.", touching.join(", ")));
    }
    (segments, warnings)
}

#[cfg(test)]
mod tests {
    use super::expected_parts;

    #[test]
    fn accents_and_dots_count_as_parts() {
        let parts = |text: &str| text.chars().map(expected_parts).collect::<Vec<_>>();
        assert_eq!(parts("aijçøł%…"), [1, 2, 2, 1, 1, 1, 3, 3]);
        assert_eq!(parts("éíüïếẹ"), [2, 2, 3, 3, 3, 2]);
    }
}
