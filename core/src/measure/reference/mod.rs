//! Measures the style of a reference image.
//!
//! Only aggregate numbers leave this module. Letter shapes exist in memory while an image is measured and are never
//! returned, matched one by one, or stored. See hard rules 1 and 2 in CLAUDE.md.

mod coverage;
mod page;
mod raster;
mod segment;

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::FRAC_PI_4;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use self::coverage::{Coverage, FAINT};
use self::page::{MAX_MARKS, Mark, Page, coarse_skew, decode, find_marks, to_ink};
use self::raster::Grid;
pub use self::segment::Segment;
use self::segment::segment;
use super::shape::Letter;
use super::style::{Measured, Property, ReferenceStyle, Unit, Value, round_to};
use super::{letter, median};
use crate::catalog;

const CROP_MARGIN: usize = 3;
/// The accuracy goal. Confidence falls to one half when a measurement's likely error reaches it.
const TARGET_ERROR: f64 = 0.05;
/// Typical error in pixels when locating a pair of edges in a slightly soft image.
const EDGE_ERROR: f64 = 0.25;
/// Usual x-height relative to cap height. Only used to choose where on a letter to look, never as a result.
const TYPICAL_X_HEIGHT: f64 = 0.72;
const LETTER_COUNT: f64 = 52.0;
const LONGEST_TEXT: usize = 200;
const MAX_ANGLE: f64 = 45.0;

const NEEDS_STEM: &str = "Needs a letter with a straight stem, such as H or n.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReferenceError {
    #[error("{0}")]
    Unreadable(&'static str),
    #[error("The letter boxes do not match this image. Read the image again.")]
    WrongCorrection,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MarkBox {
    pub id: u32,
    /// Left, top, right, and bottom in pixels of the straightened page.
    #[serde(rename = "box")]
    pub edges: [usize; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Analysis {
    pub width: usize,
    pub height: usize,
    /// Degrees that the image was rotated to straighten it.
    pub angle: f64,
    /// Size before straightening. Large images are reduced first, so this can differ from the file.
    pub image_width: usize,
    pub image_height: usize,
    pub marks: Vec<MarkBox>,
    pub segments: Vec<Segment>,
    pub warnings: Vec<String>,
    #[serde(flatten)]
    pub style: ReferenceStyle,
}

/// The user's version of the letter mapping, in the page rotation it was made for.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Correction {
    pub angle: f64,
    pub segments: Vec<Segment>,
}

impl Correction {
    fn suits(&self, page: &Page) -> bool {
        let used: Vec<u32> = self.segments.iter().flat_map(|segment| segment.marks.iter().copied()).collect();
        let distinct: BTreeSet<u32> = used.iter().copied().collect();
        used.len() == distinct.len()
            && distinct.iter().all(|mark| page.marks.contains_key(mark))
            && self.segments.iter().all(|segment| !segment.marks.is_empty())
    }
}

/// How wide a letter usually is, compared with the average letter of the same font.
fn typical_width(letter: char) -> Option<f64> {
    static WIDTHS: LazyLock<BTreeMap<char, f64>> = LazyLock::new(|| {
        let relative = |letter: char| {
            let widths = catalog::entries()
                .iter()
                .filter_map(|entry| Some(entry.letter_widths.get(&letter)? / entry.measurements.average_width));
            Some((letter, median(widths.collect())?))
        };
        ('a'..='z').chain('A'..='Z').filter_map(relative).collect()
    });
    WIDTHS.get(&letter).copied()
}

pub fn analyze(data: &[u8], text: &str, correction: Option<&Correction>) -> Result<Analysis, ReferenceError> {
    if text.trim().is_empty() {
        return Err(ReferenceError::Unreadable("Type the text that the image shows."));
    }
    if text.chars().count() > LONGEST_TEXT {
        return Err(ReferenceError::Unreadable("Use an image and text of at most 200 characters."));
    }
    let gray = decode(data)?;
    let (image_width, image_height) = (gray.width, gray.height);
    let (ink, noise) = to_ink(gray)?;
    let (page, segments, warnings, angle) = match correction {
        Some(correction) => {
            if !(-MAX_ANGLE..=MAX_ANGLE).contains(&correction.angle) || correction.segments.len() > MAX_MARKS {
                return Err(ReferenceError::WrongCorrection);
            }
            let page = find_marks(ink.rotated(correction.angle), noise)?;
            if !correction.suits(&page) {
                return Err(ReferenceError::WrongCorrection);
            }
            (page, correction.segments.clone(), Vec::new(), correction.angle)
        }
        None => straighten(&ink, noise, text)?,
    };
    let (normalized_by, measurements) = measure(&page, &segments, correction.is_some());
    let mark = |mark: &Mark| MarkBox { id: mark.id, edges: [mark.x0, mark.y0, mark.x1, mark.y1] };
    Ok(Analysis {
        width: page.ink.width,
        height: page.ink.height,
        angle,
        image_width,
        image_height,
        marks: page.marks.values().map(mark).collect(),
        segments,
        warnings,
        style: ReferenceStyle { normalized_by, measurements },
    })
}

type Straightened = (Page, Vec<Segment>, Vec<String>, f64);

fn straighten(ink: &Grid<f32>, noise: f64, text: &str) -> Result<Straightened, ReferenceError> {
    let angle = coarse_skew(ink);
    let page = find_marks(ink.rotated(angle), noise)?;
    let (segments, warnings) = segment(&page, text);
    let slopes = baselines(&page, &segments).values().map(|line| line.slope).filter(|&slope| slope != 0.0).collect();
    if let Some(slope) = median(slopes) {
        let refined = round_to(angle + slope.atan().to_degrees(), 2);
        // Rotating blurs the edges a little, so a tilt that cannot affect the results is left alone.
        let refined = if refined.abs() < 0.3 { 0.0 } else { refined };
        if (refined - angle).abs() >= 0.05 {
            let page = find_marks(ink.rotated(refined), noise)?;
            let (segments, warnings) = segment(&page, text);
            return Ok((page, segments, warnings, refined));
        }
    }
    Ok((page, segments, warnings, angle))
}

fn boxes<'a>(page: &'a Page, segment: &'a Segment) -> impl Iterator<Item = &'a Mark> {
    segment.marks.iter().filter_map(|mark| page.marks.get(mark))
}

fn middle(page: &Page, segment: &Segment) -> f64 {
    let left = boxes(page, segment).map(|mark| mark.x0).min().unwrap_or(0);
    let right = boxes(page, segment).map(|mark| mark.x1).max().unwrap_or(0);
    (left + right) as f64 / 2.0
}

fn crop(page: &Page, segment: &Segment, baseline: f64) -> Coverage {
    let edge = |pick: fn(&Mark) -> usize| boxes(page, segment).map(pick);
    let left = edge(|mark| mark.x0).min().unwrap_or(0).saturating_sub(CROP_MARGIN);
    let top = edge(|mark| mark.y0).min().unwrap_or(0).saturating_sub(CROP_MARGIN);
    let right = (edge(|mark| mark.x1).max().unwrap_or(0) + CROP_MARGIN).min(page.ink.width);
    let bottom = (edge(|mark| mark.y1).max().unwrap_or(0) + CROP_MARGIN).min(page.ink.height);
    let (width, height) = (right - left, bottom - top);
    let positions = || (top..bottom).flat_map(|y| (left..right).map(move |x| (x, y)));

    let own = positions().map(|(x, y)| segment.marks.contains(&page.labels.at(x, y))).collect();
    let own = Grid { width, height, cells: own };
    // Soft edge pixels fall outside the thresholded mark, so the mask reaches a little past it.
    let near = own.grown(2);
    let ink = |((x, y), (own, near)): ((usize, usize), (&bool, &bool))| {
        let is_free = *own || page.labels.at(x, y) == 0;
        if *near && is_free { f64::from(page.ink.at(x, y)) } else { 0.0 }
    };
    let cells = positions().zip(own.cells.iter().zip(&near.cells)).map(ink).collect();
    Coverage::new(Grid { width, height, cells }, left as f64, baseline - top as f64)
}

struct Line {
    slope: f64,
    intercept: f64,
}

fn baselines(page: &Page, segments: &[Segment]) -> BTreeMap<usize, Line> {
    let mut points: BTreeMap<usize, Vec<(f64, f64)>> = BTreeMap::new();
    for segment in segments.iter().filter(|segment| segment.sits_on_the_baseline()) {
        if let Some(bounds) = crop(page, segment, 0.0).bounds() {
            points.entry(segment.line).or_default().push((middle(page, segment), -bounds.y0));
        }
    }
    let line = |(line, found): (usize, Vec<(f64, f64)>)| {
        let pairs = found.iter().enumerate().flat_map(|(index, a)| found[index + 1..].iter().map(move |b| (a, b)));
        let slopes = pairs.filter(|(a, b)| a.0 != b.0).map(|(a, b)| (b.1 - a.1) / (b.0 - a.0)).collect();
        // Two letters could disagree because of their design, so a slope needs a third.
        let slope = median(slopes).filter(|_| found.len() >= 3).unwrap_or(0.0);
        let intercept = median(found.iter().map(|(x, y)| y - slope * x).collect())?;
        Some((line, Line { slope, intercept }))
    };
    points.into_iter().filter_map(line).collect()
}

/// Letters that show a measurement, with how well they stand in for the letter a font is measured by.
type Tier = (&'static str, f64);

const STEMS: &[Tier] = &[("HI", 1.0), ("EFLTDPRBK", 0.9), ("hnmrikbpu", 0.6)];
const SLANTED: &[Tier] = &[("HIEFLBDKPRNM", 1.0), ("lhbkimnrpu", 0.9)];
const FEET: &[Tier] = &[("H", 1.0), ("FPKRT", 0.9), ("hnmk", 0.8)];
const CAP_TOPS: &[Tier] = &[("HIEFKLMNTXZBDPR", 1.0)];
const X_TOPS: &[Tier] = &[("xzvw", 1.0), ("nmruaeosc", 0.7)];
const ASCENDERS: &[Tier] = &[("d", 1.0), ("bhkl", 0.95)];
const DESCENDERS: &[Tier] = &[("pq", 1.0), ("gyj", 0.4)];
const BARS: &[Tier] = &[("H", 1.0), ("EFLZ", 0.6)];
const BOWLS: &[Tier] = &[("o", 1.0), ("O", 0.7), ("ce", 0.6)];
/// Straight sides show the font's own spacing. Kerning and curves change it next to other letters.
const NEIGHBORS: &[(&str, &str, f64)] = &[("n", "n", 1.0), ("hnm", "nmr", 0.9), ("hnmuidl", "hnmrikblpu", 0.3)];

/// How far across each letter its horizontal stroke is free of stems and serifs.
fn bar_position(letter: char) -> f64 {
    match letter {
        'E' | 'L' => 0.65,
        'F' => 0.55,
        _ => 0.5,
    }
}

/// Every usable letter on the page.
struct Letters {
    all: Vec<(char, Coverage)>,
    /// Neighbors on the same line, by their positions in `all`.
    pairs: Vec<(usize, usize)>,
}

impl Letters {
    fn read(page: &Page, segments: &[Segment], lines: &BTreeMap<usize, Line>) -> Self {
        let mut letters = Self { all: Vec::new(), pairs: Vec::new() };
        let mut previous: Option<usize> = None;
        for segment in segments {
            let line = segment.letter().zip(lines.get(&segment.line));
            let Some((letter, line)) = line else {
                previous = None;
                continue;
            };
            let baseline = line.intercept + line.slope * middle(page, segment);
            let current = letters.all.len();
            letters.all.push((letter, crop(page, segment, baseline)));
            letters.pairs.extend(previous.filter(|&line| line == segment.line).map(|_| (current - 1, current)));
            previous = Some(segment.line);
        }
        letters
    }

    fn among<'a>(&'a self, wanted: &'a str) -> impl Iterator<Item = &'a (char, Coverage)> {
        self.all.iter().filter(move |(letter, _)| wanted.contains(*letter))
    }

    /// Values from the best group of letters that has any, and how far to trust that group.
    fn best<T>(&self, tiers: &[Tier], measure: impl Fn(char, &Coverage) -> Option<T>) -> Option<(Vec<T>, f64)> {
        tiers.iter().find_map(|&(wanted, trust)| {
            let values: Vec<T> = self.among(wanted).filter_map(|(letter, shape)| measure(*letter, shape)).collect();
            (!values.is_empty()).then_some((values, trust))
        })
    }

    fn upright(&self, slant: f64) -> Self {
        let all = self.all.iter().map(|(letter, shape)| (*letter, shape.upright(slant))).collect();
        Self { all, pairs: self.pairs.clone() }
    }

    fn gaps(&self) -> Option<(Vec<f64>, f64)> {
        NEIGHBORS.iter().find_map(|&(first, second, trust)| {
            let gap = |&(a, b): &(usize, usize)| {
                let ((left, a), (right, b)) = (&self.all[a], &self.all[b]);
                let is_wanted = first.contains(*left) && second.contains(*right);
                is_wanted.then(|| Some(b.bounds()?.x0 - a.bounds()?.x1)).flatten()
            };
            let found: Vec<f64> = self.pairs.iter().filter_map(gap).collect();
            (!found.is_empty()).then_some((found, trust))
        })
    }

    /// Mean ink width in pixels, corrected for which letters the text happens to use, and how many letters it has.
    ///
    /// Text rich in "i" and "l" would otherwise look narrow. The correction uses how wide each letter is relative to
    /// the average in the catalog fonts.
    fn average_width(&self) -> Option<(f64, f64)> {
        let mut widths: BTreeMap<char, Vec<f64>> = BTreeMap::new();
        for (letter, shape) in &self.all {
            widths.entry(*letter).or_default().push(shape.bounds()?.width());
        }
        let measured: f64 = widths.values().map(|widths| mean(widths)).sum();
        let typical: f64 = widths.keys().filter_map(|&letter| typical_width(letter)).sum();
        (typical > 0.0).then(|| (measured / typical, widths.len() as f64))
    }
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

fn deviation(values: &[f64]) -> f64 {
    let mean = mean(values);
    (values.iter().map(|value| (value - mean).powi(2)).sum::<f64>() / values.len() as f64).sqrt()
}

fn trusted(relative_error: f64) -> f64 {
    1.0 / (1.0 + (relative_error / TARGET_ERROR).powi(2))
}

/// Combines values in pixels into one, in units of `unit`. `pixels` is the size of what was measured.
fn summarize(values: &[f64], unit: f64, trust: f64, pixels: Option<f64>) -> Option<Measured> {
    let middle = median(values.to_vec())?;
    let size = pixels.unwrap_or(middle.abs());
    let off = median(values.iter().map(|value| (value - middle).abs()).collect())?;
    let spread = if middle == 0.0 { 0.0 } else { off / middle.abs() };
    let likely_error = (EDGE_ERROR / size.max(0.1)).hypot(spread / (values.len() as f64).sqrt());
    Some(Measured::new(Value::Number(middle / unit), trust * trusted(likely_error)))
}

/// Extra partly covered pixels per edge, beyond the one that any crisp edge can have.
fn softness(shape: &Coverage, cap: f64) -> f64 {
    let row = (shape.baseline - 0.3 * cap).floor();
    if row < 0.0 || row >= shape.ink.height as f64 {
        return 0.0;
    }
    let partly = shape.ink.row(row as usize).iter().filter(|&&ink| ink > FAINT && ink < 1.0 - FAINT).count();
    let edges = (2 * shape.rows(0.3 * cap).len()).max(1);
    (partly as f64 / edges as f64 - 1.0).max(0.0)
}

fn roundness(upright: &Letters, cap: f64, stem: f64) -> Option<Measured> {
    let (corners, trust) = upright.best(FEET, |_, shape| letter::corner_roundness(shape, cap))?;
    // Blur rounds off square corners, so softer edges make this measurement less certain.
    let stemmed = FEET.iter().flat_map(|(wanted, _)| upright.among(wanted));
    let blur = median(stemmed.map(|(_, shape)| softness(shape, cap)).collect())?;
    let roundness = median(corners)?;
    // Roundness is a square root of missing area, so a sliver of lost ink makes a square corner look clearly round.
    // This is how much smaller the value would be if edge error caused that much of the missing area.
    let lost_ink = EDGE_ERROR * (1.0 + blur) / stem;
    let error = roundness - (roundness.powi(2) - lost_ink / (1.0 - FRAC_PI_4)).max(0.0).sqrt();
    // Fonts in the catalog differ by about 0.3, so an error of half that says little about the style.
    let likely_error = (EDGE_ERROR / 2.0 / stem).hypot(error / 0.15 * TARGET_ERROR);
    Some(Measured::new(Value::Number(roundness), trust * trusted(likely_error)))
}

fn serifs(upright: &Letters, cap: f64, stem: f64) -> Option<Measured> {
    let (votes, trust) = upright.best(FEET, |_, shape| letter::has_serif(shape, cap))?;
    let share = votes.iter().filter(|&&vote| vote).count() as f64 / votes.len() as f64;
    let agreement = (2.0 * share - 1.0).abs();
    Some(Measured::new(Value::Flag(share > 0.5), trust * agreement * trusted(EDGE_ERROR / stem)))
}

fn contrast(upright: &Letters) -> Option<Measured> {
    let (contrasts, trust) = upright.best(BOWLS, |_, shape| letter::stroke_contrast(shape))?;
    let thin = upright.among("oOce").filter_map(|(_, shape)| letter::bar_thickness(shape, 0.5)).reduce(f64::min);
    summarize(&contrasts, 1.0, trust, thin)
}

type Measurements = (Option<Unit>, BTreeMap<Property, Measured>);

fn measure(page: &Page, segments: &[Segment], is_corrected: bool) -> Measurements {
    let lines = baselines(page, segments);
    let letters = Letters::read(page, segments, &lines);
    let top = |_, shape: &Coverage| shape.bounds().map(|bounds| bounds.y1);
    let caps = letters.best(CAP_TOPS, top).and_then(|(tops, _)| median(tops));
    let small = letters.best(X_TOPS, top);
    let small_height = small.as_ref().and_then(|(tops, _)| median(tops.clone()));
    let (unit, normalized_by, cap) = match (caps, small_height) {
        (Some(cap), _) => (cap, Unit::CapHeight, cap),
        (None, Some(height)) => (height, Unit::XHeight, height / TYPICAL_X_HEIGHT),
        (None, None) => {
            let missing = Measured::missing("Needs letters such as H, E, x, or n that sit on the baseline.");
            return (None, Property::ALL.map(|property| (property, missing.clone())).into());
        }
    };
    let mut general = trusted(page.noise / 4.0);
    if caps.is_none() {
        general *= 0.7;
    }
    if !is_corrected && segments.iter().any(|segment| segment.text.chars().count() != 1) {
        general *= 0.85;
    }

    let slants = letters.best(SLANTED, |letter, shape| {
        let is_tall = letter.is_uppercase() || "lhbk".contains(letter);
        letter::slant(shape, if is_tall { cap } else { TYPICAL_X_HEIGHT * cap })
    });
    let page_slope = median(lines.values().map(|line| line.slope).collect()).unwrap_or(0.0);
    let slant = slants.and_then(|(slants, trust)| {
        // Letters lean relative to the baseline, not the page.
        let slant = median(slants.clone())? - page_slope.atan().to_degrees();
        let spread = deviation(&slants) / (slants.len() as f64).sqrt();
        // Half a degree is the accuracy goal for slant, so it plays the role that 5% plays elsewhere.
        let error = (EDGE_ERROR / (0.5 * cap)).to_degrees().hypot(spread);
        Some((slant, trust * trusted(error / 0.5 * TARGET_ERROR)))
    });
    let upright = letters.upright(slant.map_or(0.0, |(slant, _)| slant));
    let summary =
        |found: Option<(Vec<f64>, f64)>| found.and_then(|(values, trust)| summarize(&values, unit, trust, None));
    let stems = upright.best(STEMS, |_, shape| letter::stem_width(shape, cap));
    let stem = stems.as_ref().and_then(|(stems, _)| median(stems.clone())).unwrap_or(0.0).max(0.1);
    let bars = upright.best(BARS, |letter, shape| letter::bar_thickness(shape, bar_position(letter)));
    let depth = |_, shape: &Coverage| shape.bounds().map(|bounds| -bounds.y0);
    let width = upright.average_width().map(|(width, count)| {
        // Relative letter widths differ between designs by about 12%, measured across the catalog. The error shrinks as
        // more of the alphabet appears and vanishes when all of it does.
        let error = 0.12 * ((1.0 - count / LETTER_COUNT) / count).sqrt();
        Measured::new(Value::Number(width / unit), trusted(error))
    });

    let measured = Property::ALL.map(|property| {
        let (found, needs) = match property {
            Property::XHeightRatio => (
                summary(small.clone().filter(|_| caps.is_some())),
                "Needs a capital such as H and a small letter such as x.",
            ),
            Property::AscenderRatio => (summary(letters.best(ASCENDERS, top)), "Needs b, d, h, k, or l."),
            Property::DescenderRatio => (summary(letters.best(DESCENDERS, depth)), "Needs p, q, g, y, or j."),
            Property::VerticalStem => (summary(stems.clone()), NEEDS_STEM),
            Property::HorizontalStem => (summary(bars.clone()), "Needs H, E, F, L, or Z."),
            Property::Contrast => (contrast(&upright), "Needs a round letter such as o."),
            Property::AverageWidth => (width.clone(), "Needs some letters."),
            Property::SlantDegrees => {
                let slant = slant.map(|(slant, trust)| Measured::new(Value::Number(slant), trust));
                (slant, "Needs a letter with a straight stem, such as H, l, or n.")
            }
            Property::Spacing => {
                (summary(upright.gaps()), "Needs neighboring letters with straight sides, such as nn or hi.")
            }
            Property::CornerRoundness => (roundness(&upright, cap, stem), NEEDS_STEM),
            Property::HasSerifs => (serifs(&upright, cap, stem), NEEDS_STEM),
        };
        let mut found = found.unwrap_or_else(|| Measured::missing(needs));
        found.value = found.value.map(Value::rounded);
        found.confidence = round_to(found.confidence * general, 2);
        (property, found)
    });
    (Some(normalized_by), measured.into())
}
