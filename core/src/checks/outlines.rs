//! Checks that edited outlines and metrics are still sound, compared with the base font before the edits.

use std::collections::{BTreeMap, BTreeSet};

use kurbo::{Affine, BezPath};
use linesweeper::FillRule;
use rayon::prelude::*;
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::tables::glyf::Glyph;

use super::{FONTRIPPER, Finding, Severity};
use crate::error::Result;
use crate::geometry::{draw, listed, smallest_part};
use crate::glyphs::{Placed, load, resolve_point_anchors};
use crate::merge::filled;
use crate::names::{Names, glyph_names};
use crate::outline::{Contour, bounds, from_path, to_path};

/// The TrueType specification's limit for the grid that glyphs are drawn on.
const MAX_COORDINATE: f64 = 16384.0;
const SHOWN: usize = 10;

struct Font<'a> {
    font: FontRef<'a>,
    placed: Vec<Placed>,
    contours: Vec<Vec<Contour>>,
    characters: BTreeSet<u32>,
}

impl<'a> Font<'a> {
    fn read(data: &'a [u8]) -> Result<Self> {
        let font = FontRef::new(data)?;
        let mut placed = load(&font)?;
        resolve_point_anchors(&mut placed)?;
        let contours = |index: usize| {
            let mut path = BezPath::new();
            draw(&placed, index, Affine::IDENTITY, &mut path)?;
            Ok(from_path(&path))
        };
        let contours = (0..placed.len()).map(contours).collect::<Result<_>>()?;
        let characters = skrifa::MetadataProvider::charmap(&font).mappings().map(|(code, _)| code).collect();
        Ok(Self { font, placed, contours, characters })
    }

    fn width(&self, glyph: usize) -> f64 {
        self.placed.get(glyph).map_or(0.0, |entry| entry.edges[1] - entry.edges[0])
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Problem {
    Crosses,
    Winding,
    Degenerate,
    Closed,
    Broken,
    Touching,
}

impl Problem {
    fn describe(self) -> (Severity, &'static str, &'static str) {
        match self {
            Self::Crosses => (
                Severity::Error,
                "Lines that cross",
                "An outline crosses itself or another outline, which can leave gaps or marks when printed or cut.",
            ),
            Self::Winding => (
                Severity::Error,
                "Wrong contour direction",
                "An inner outline runs the same way as the shape around it, so its counter fills in.",
            ),
            Self::Degenerate => (Severity::Error, "Open contours", "An outline has too few points to enclose a shape."),
            Self::Closed => (
                Severity::Error,
                "Closed counters",
                "The space inside these letters filled in. Try less weight, more width, or less rounding.",
            ),
            Self::Broken => (
                Severity::Error,
                "Broken strokes",
                "Thin strokes in these letters came apart. Try more weight or less contrast.",
            ),
            Self::Touching => {
                (Severity::Warning, "Parts that touch", "Separate parts, such as an accent and its letter, now touch.")
            }
        }
    }
}

/// What a glyph looks like once it is filled in.
#[derive(Default)]
struct Drawn {
    shapes: usize,
    counters: usize,
    problem: Option<Problem>,
}

impl Drawn {
    fn new(contours: &[Contour], smallest: f64) -> Self {
        let path = to_path(contours);
        let areas = |rule| filled(&path, rule).map(|path| from_path(&path).iter().map(Contour::area).collect());
        let (Ok(by_winding), Ok(by_parity)) = (areas(FillRule::NonZero), areas(FillRule::EvenOdd)) else {
            return Self { problem: Some(Problem::Crosses), ..Self::default() };
        };
        let (by_winding, by_parity): (Vec<f64>, Vec<f64>) = (by_winding, by_parity);
        let total = |areas: &[f64]| areas.iter().map(|area| area.abs()).sum::<f64>();
        let drawn: f64 = contours.iter().map(|contour| contour.area().abs()).sum();
        // Filling by parity ignores direction, so it only changes a glyph whose lines cross.
        let problem = if (drawn - total(&by_parity)).abs() > smallest {
            Some(Problem::Crosses)
        } else if (by_winding.iter().sum::<f64>() - by_parity.iter().sum::<f64>()).abs() > smallest {
            Some(Problem::Winding)
        } else {
            None
        };
        let count = |sign: f64| by_winding.iter().filter(|&area| area * sign > smallest).count();
        Self { shapes: count(1.0), counters: count(-1.0), problem }
    }
}

/// Returns the problems that a glyph has, and whether the base font already had each of them.
fn compare(now: &[Contour], then: &[Contour], smallest: f64) -> Vec<(Problem, bool)> {
    let (new, old) = (Drawn::new(now, smallest), Drawn::new(then, smallest));
    let mut problems: Vec<(Problem, bool)> =
        new.problem.map(|problem| (problem, old.problem == Some(problem))).into_iter().collect();
    // Counting the parts of a glyph means nothing if its lines already crossed in the base font.
    if old.problem != Some(Problem::Crosses) {
        let mut add = |wrong: bool, problem| problems.extend(wrong.then_some((problem, false)));
        add(new.counters < old.counters, Problem::Closed);
        add(new.shapes > old.shapes, Problem::Broken);
        add(new.shapes < old.shapes && new.counters >= old.counters, Problem::Touching);
    }
    problems
}

/// TrueType closes every contour by itself, so a contour with too few points is what an open one looks like.
fn is_degenerate(placed: Option<&Placed>) -> bool {
    let Some(Placed { glyph: Glyph::Simple(glyph), .. }) = placed else {
        return false;
    };
    glyph.contours.iter().any(|contour| contour.len() < 3 && contour.iter().all(|point| point.on_curve))
}

pub(crate) fn check_outlines(after: &[u8], before: &[u8]) -> Result<Vec<Finding>> {
    let (now, then) = (Font::read(after)?, Font::read(before)?);
    let names = glyph_names(&now.font)?;
    let name = |glyph: usize| names.get(glyph).cloned().unwrap_or_else(|| format!("glyph{glyph:05}"));
    let smallest = smallest_part(now.font.head()?.units_per_em().into());
    let mut findings = Vec::new();

    let empty = |font: &Font, glyph: usize| font.contours.get(glyph).is_none_or(Vec::is_empty);
    let mut missing: Vec<String> =
        then.characters.difference(&now.characters).map(|code| format!("U+{code:04X}")).collect();
    missing.extend((0..then.contours.len()).filter(|&glyph| empty(&now, glyph) && !empty(&then, glyph)).map(name));
    if !missing.is_empty() {
        let glyphs = listed(&missing, SHOWN);
        let detail = format!("These were in the base font and are now missing or empty. Glyphs: {glyphs}.");
        findings.push(Finding::new(Severity::Error, "Missing glyphs", detail, FONTRIPPER));
    }

    let glyphs = 0..now.contours.len();
    let compared: Vec<(usize, Vec<(Problem, bool)>)> = glyphs
        .into_par_iter()
        .map(|glyph| {
            let both = !empty(&now, glyph) && !empty(&then, glyph);
            let mut problems =
                if both { compare(&now.contours[glyph], &then.contours[glyph], smallest) } else { Vec::new() };
            if is_degenerate(now.placed.get(glyph)) {
                problems.push((Problem::Degenerate, is_degenerate(then.placed.get(glyph))));
            }
            (glyph, problems)
        })
        .collect();
    let mut found: BTreeMap<(Problem, bool), Vec<String>> = BTreeMap::new();
    for (glyph, problems) in compared {
        for key in problems {
            found.entry(key).or_default().push(name(glyph));
        }
    }
    for ((problem, in_base), glyphs) in found {
        let (severity, title, detail) = problem.describe();
        let same = if in_base { " The base font has the same problem." } else { "" };
        let detail = format!("{detail}{same} Glyphs: {}.", listed(&glyphs, SHOWN));
        let finding = Finding::new(severity, title, detail, FONTRIPPER);
        findings.push(if in_base { finding.inherited() } else { finding });
    }

    let metrics = bad_metrics(&now, &then, name)?;
    findings
        .extend(metrics.iter().map(|problem| Finding::new(Severity::Error, "Invalid metrics", problem, FONTRIPPER)));
    findings.extend(check_style_name(&now)?);
    Ok(findings)
}

fn bad_metrics(now: &Font, then: &Font, name: impl Fn(usize) -> String) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    let glyphs = || 0..now.placed.len();
    let lost: Vec<String> =
        glyphs().filter(|&glyph| now.width(glyph) == 0.0 && then.width(glyph) > 0.0).map(&name).collect();
    if !lost.is_empty() {
        problems.push(format!("These glyphs have no width left: {}.", listed(&lost, SHOWN)));
    }
    let reaches_out = |glyph: &usize| {
        let bounds = bounds(&now.contours[*glyph]).unwrap_or_default();
        [bounds.x0, bounds.y0, bounds.x1, bounds.y1].iter().any(|edge| edge.abs() >= MAX_COORDINATE)
    };
    let far: Vec<String> = glyphs().filter(reaches_out).map(&name).collect();
    if !far.is_empty() {
        let glyphs = listed(&far, SHOWN);
        problems.push(format!("These glyphs reach outside the drawing area that fonts allow: {glyphs}."));
    }
    let (head, hhea, os2) = (now.font.head()?, now.font.hhea()?, now.font.os2()?);
    if hhea.ascender().to_i16() <= 0 || hhea.descender().to_i16() > 0 {
        problems
            .push("The line height is invalid: the ascent must be above the baseline and the descent below it.".into());
    }
    let cut_off = |limit: u16, reach: i32| i32::from(limit) < reach;
    if cut_off(os2.us_win_ascent(), head.y_max().into()) || cut_off(os2.us_win_descent(), -i32::from(head.y_min())) {
        problems.push("Tall glyphs would be cut off on Windows.".into());
    }
    Ok(problems)
}

/// Apps pair upright and italic fonts by their names, and Fontspector trusts the name without looking at the slant.
fn check_style_name(now: &Font) -> Result<Option<Finding>> {
    let names = Names::read(&now.font)?;
    let style = names.best(17).or_else(|| names.best(2)).unwrap_or_default().to_lowercase();
    let is_slanted = now.font.post()?.italic_angle().to_f64() != 0.0;
    let detail = "Slanted fonts need “Italic” in their style name, and upright fonts must not have it.";
    let finding = || Finding::new(Severity::Error, "Slant and style name disagree", detail, FONTRIPPER);
    Ok((style.contains("italic") != is_slanted).then(finding))
}

#[cfg(test)]
mod tests {
    use write_fonts::FontBuilder;
    use write_fonts::read::tables::glyf::CurvePoint;
    use write_fonts::tables::glyf::SimpleGlyph;

    use super::*;
    use crate::file::{add_header_tables, add_outlines, copy_rest};
    use crate::glyphs::assemble;
    use crate::header::Patches;
    use crate::merge::merge_font;

    type Outline = &'static [(i16, i16)];

    const OUTER: Outline = &[(50, 0), (50, 700), (450, 700), (450, 0)];
    const COUNTER: Outline = &[(150, 100), (350, 100), (350, 600), (150, 600)];
    const CROSSING: Outline = &[(50, 0), (450, 700), (50, 700), (450, 0)];
    const GOOD: &[Outline] = &[OUTER, COUNTER];

    /// A small font whose first letter is replaced.
    fn font_with(outlines: &[Outline], width: f64) -> Vec<u8> {
        let source = merge_font(include_bytes!("../../tests/reference/vertical.ttf")).unwrap();
        let font = FontRef::new(&source).unwrap();
        let mut placed = load(&font).unwrap();
        let letter = skrifa::MetadataProvider::charmap(&font).map('A').unwrap().to_u32() as usize;
        let contour =
            |points: &Outline| points.iter().map(|&(x, y)| CurvePoint::new(x, y, true)).collect::<Vec<_>>().into();
        let contours: Vec<_> = outlines.iter().map(contour).collect();
        let entry = &mut placed[letter];
        entry.glyph = if contours.is_empty() {
            Glyph::Empty
        } else {
            Glyph::Simple(SimpleGlyph { contours, ..Default::default() })
        };
        (entry.edges[0], entry.edges[1]) = (0.0, width);
        let outlines = assemble(placed, true).unwrap();
        let mut patches = Patches::new(&font).unwrap();
        patches.set_extents(&outlines);
        let mut builder = FontBuilder::new();
        add_outlines(&mut builder, outlines);
        add_header_tables(&mut builder, patches);
        copy_rest(&mut builder, &font, &[]).unwrap();
        builder.build()
    }

    fn problems(after: &[Outline], before: &[Outline]) -> Vec<(String, Severity, bool)> {
        let findings = check_outlines(&font_with(after, 500.0), &font_with(before, 500.0)).unwrap();
        findings.into_iter().map(|finding| (finding.title, finding.severity, finding.in_base)).collect()
    }

    #[test]
    fn a_sound_font_has_no_findings() {
        assert_eq!(problems(GOOD, GOOD), []);
    }

    #[test]
    fn damage_is_an_error() {
        let split: &[Outline] =
            &[&[(50, 0), (50, 300), (450, 300), (450, 0)], &[(50, 400), (50, 700), (450, 700), (450, 400)]];
        let filled_counter: Outline = &[(150, 600), (350, 600), (350, 100), (150, 100)];
        let cases: [(&[Outline], &str); 7] = [
            (&[OUTER], "Closed counters"),
            (&[OUTER, filled_counter], "Wrong contour direction"),
            (&[CROSSING, COUNTER], "Lines that cross"),
            (split, "Broken strokes"),
            (&[], "Missing glyphs"),
            (&[OUTER, COUNTER, &[(10, 10), (20, 20)]], "Open contours"),
            (&[&[(50, 0), (50, 16384), (450, 16384), (450, 0)], COUNTER], "Invalid metrics"),
        ];
        for (after, title) in cases {
            let found = problems(after, GOOD);
            assert!(found.contains(&(title.into(), Severity::Error, false)), "{title}: {found:?}");
        }
    }

    #[test]
    fn lost_width_is_an_error() {
        let findings = check_outlines(&font_with(GOOD, 0.0), &font_with(GOOD, 500.0)).unwrap();
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!((findings[0].severity, findings[0].title.as_str()), (Severity::Error, "Invalid metrics"));
    }

    #[test]
    fn problems_that_the_base_already_has_are_warnings() {
        assert_eq!(problems(&[CROSSING], &[CROSSING]), [("Lines that cross".into(), Severity::Warning, true)]);
    }

    #[test]
    fn parts_that_touch_are_a_warning() {
        let apart: &[Outline] =
            &[&[(50, 0), (50, 300), (450, 300), (450, 0)], &[(50, 400), (50, 700), (450, 700), (450, 400)]];
        assert_eq!(problems(&[OUTER], apart), [("Parts that touch".into(), Severity::Warning, false)]);
    }
}
