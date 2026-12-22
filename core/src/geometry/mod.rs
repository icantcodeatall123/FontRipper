//! Outline edits for properties that the base font has no variable axis for.

mod offset;
mod outlines;
mod rounding;
mod strokes;
mod x_height;

use rayon::prelude::*;

use crate::error::ot_round;
use crate::header::{HHEA, POST};
use crate::measure::{Drawing, Letter, letter};
use crate::merge::merged;
use crate::outline::{Contour, to_path};
use crate::recipe::Step;
use offset::{edge_shifts, shifted};
use outlines::Shape;
pub use outlines::{Outlines, draw};

/// Tried in order, for glyphs whose counters or parts would not survive the full change.
const STRENGTHS: [f64; 5] = [1.0, 0.75, 0.5, 0.25, 0.0];
/// Growth in ems that is tried before less strength. Letters such as k join their arms at a single point, and one or two units of
/// growth keep that join closed without a visible change in weight.
const MENDS: [f64; 2] = [0.0015, 0.003];
const MAX_CLEANUPS: usize = 4;
/// The glyph for missing characters.
const NOTDEF: usize = 0;
const LISTED: usize = 8;

const ITALIC_ANGLE: usize = 4;
const CARET_RISE: usize = 18;
const CARET_RUN: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct CannotEdit(pub String);

/// Every edit, with the axis that does the same. Real axes were drawn by the font's designers, so an edit is only
/// offered when the font has no axis for it.
const EDITS: [(&str, Option<&str>); 7] = [
    ("weight", Some("wght")),
    ("width", Some("wdth")),
    ("contrast", Some("YOPQ")),
    ("x_height", Some("YTLC")),
    ("slant", Some("slnt")),
    ("round", None),
    ("tracking", None),
];

pub fn axis_for(step: &Step) -> Option<&'static str> {
    EDITS.iter().find(|(name, _)| *name == step.name()).and_then(|(_, axis)| *axis)
}

pub fn available_edits(has_axis: impl Fn(&str) -> bool) -> Vec<&'static str> {
    EDITS.iter().filter(|(_, axis)| !axis.is_some_and(&has_axis)).map(|(name, _)| *name).collect()
}

#[derive(Clone, Copy, Debug)]
struct Proportions {
    x_height: f64,
    cap_height: f64,
    ascender: f64,
    descender: f64,
    stem: f64,
    bar: f64,
}

impl Proportions {
    fn of(outlines: &Outlines) -> Result<Self, CannotEdit> {
        Self::measure(outlines).ok_or_else(|| {
            CannotEdit(
                "This edit needs the letters H, x, d, and p to measure stroke thickness, and the base font lacks them \
                 or draws them in an unusual way."
                    .into(),
            )
        })
    }

    fn measure(outlines: &Outlines) -> Option<Self> {
        let drawing = |c: char| Some(Drawing::new(&to_path(&outlines.contours(*outlines.characters.get(&c)?))));
        let h = drawing('H')?;
        let cap_height = h.bounds()?.y1;
        let upright = h.upright(letter::slant(&h, cap_height)?);
        Some(Self {
            x_height: drawing('x')?.bounds()?.y1,
            cap_height,
            ascender: drawing('d')?.bounds()?.y1,
            descender: drawing('p')?.bounds()?.y0,
            stem: letter::stem_width(&upright, cap_height)?,
            bar: letter::bar_thickness(&upright, 0.5)?,
        })
    }
}

pub fn apply_steps(outlines: &mut Outlines, steps: &[Step]) -> Result<(), CannotEdit> {
    // The box for missing characters is a symbol, not part of the design, and often has hairline joins.
    let mut notdef = Shape::empty();
    let notdef_width = outlines.advances.get(NOTDEF).copied();
    if let Some(shape) = outlines.shapes.get_mut(NOTDEF) {
        std::mem::swap(shape, &mut notdef);
    }
    for step in steps {
        match *step {
            Step::SetAxes { .. } => {}
            Step::Weight { percent } => strokes::change_weight(outlines, percent)?,
            Step::Width { percent } => strokes::change_width(outlines, percent)?,
            Step::Contrast { percent } => strokes::change_contrast(outlines, percent)?,
            Step::XHeight { percent } => x_height::change(outlines, percent)?,
            Step::Slant { degrees } => change_slant(outlines, degrees)?,
            Step::Round { corners, terminals } => round_outlines(outlines, corners / 100.0, terminals / 100.0)?,
            Step::Tracking { amount } => change_tracking(outlines, amount),
        }
    }
    // Edited accents can reach the letter below them. Slant and tracking move points by fractions of a unit, which
    // changes what rounding does to a glyph.
    outlines.merge_touching_parts();
    let settle = Settle::new(outlines);
    let settled = each_glyph(outlines, |_, contours| {
        let original = settle.signature(contours);
        // Parts that touch are better joined than left crossing. The checks report them.
        settle.mended(contours.to_vec(), original).or_else(|| settle.cleaned(contours.to_vec(), None))
    });
    for (glyph, contours) in settled {
        if let Some(contours) = contours {
            outlines.replace(glyph, contours);
        }
    }
    if let (Some(shape), Some(width)) = (outlines.shapes.get_mut(NOTDEF), notdef_width) {
        *shape = notdef;
        outlines.advances[NOTDEF] = width;
    }
    Ok(())
}

fn each_glyph<T: Send>(outlines: &Outlines, work: impl Fn(usize, &[Contour]) -> T + Sync) -> Vec<(usize, T)> {
    let glyphs: Vec<(usize, &[Contour])> = outlines.simple().collect();
    glyphs.into_par_iter().map(|(glyph, contours)| (glyph, work(glyph, contours))).collect()
}

/// Slivers under this area are invisible and come and go with rounding.
pub fn smallest_part(units_per_em: f64) -> f64 {
    (units_per_em / 200.0).powi(2)
}

/// How many filled shapes and counters a glyph has.
type Signature = (usize, usize);

struct Settle {
    units_per_em: f64,
    smallest: f64,
}

impl Settle {
    fn new(outlines: &Outlines) -> Self {
        Self { units_per_em: outlines.units_per_em, smallest: smallest_part(outlines.units_per_em) }
    }

    fn signature(&self, contours: &[Contour]) -> Signature {
        let areas: Vec<f64> = contours.iter().map(Contour::area).collect();
        let count = |sign: f64| areas.iter().filter(|&area| area * sign > self.smallest).count();
        (count(1.0), count(-1.0))
    }

    /// The contours without any crossings, or `None` if the edit closed a counter or broke or joined parts.
    ///
    /// Without an `original` to compare with, any result is accepted.
    fn cleaned(&self, mut contours: Vec<Contour>, original: Option<Signature>) -> Option<Vec<Contour>> {
        let total = |contours: &[Contour]| contours.iter().map(Contour::area).sum::<f64>();
        // The saved font has whole-number coordinates. Rounding can cut through a join that is barely there, and
        // rounding the points where lines used to cross can make them cross again nearby.
        for _ in 0..MAX_CLEANUPS {
            let saved: Vec<Contour> = contours.iter().filter_map(Contour::rounded).collect();
            let clean = merged(&saved).ok()?;
            if original.is_some_and(|original| self.signature(&clean) != original) {
                return None;
            }
            let crossing = (total(&saved) - total(&clean)).abs() > self.smallest / 20.0;
            if !crossing && clean.len() == contours.len() {
                break;
            }
            contours = clean.into_iter().filter(|contour| contour.area().abs() > self.smallest).collect();
        }
        // Anything this small is what an edit left behind.
        if contours.iter().any(|contour| contour.area().abs() > self.smallest) {
            contours.retain(|contour| contour.area().abs() > self.smallest);
        }
        Some(contours)
    }

    fn mended(&self, contours: Vec<Contour>, original: Signature) -> Option<Vec<Contour>> {
        let grown = |contours: &[Contour], growth: f64| {
            let grow = |contour: &Contour| shifted(contour, &edge_shifts(contour, growth, growth));
            self.cleaned(contours.iter().map(grow).collect(), Some(original))
        };
        let mends = || MENDS.into_iter().map(|mend| mend * self.units_per_em);
        self.cleaned(contours.clone(), Some(original))
            .or_else(|| mends().find_map(|growth| grown(&contours, growth)))
            // Thinning can turn a narrow join inside out, which leaves pieces that only touch. Growing the pieces
            // instead of the original makes them overlap.
            .or_else(|| {
                let pieces = self.cleaned(contours, None)?;
                mends().find_map(|growth| grown(&pieces, growth))
            })
    }
}

/// Runs an edit on every glyph, at reduced strength where the full edit would damage it.
fn edit_shapes(outlines: &mut Outlines, label: &str, edit: impl Fn(usize, &[Contour], f64) -> Vec<Contour> + Sync) {
    let settle = Settle::new(outlines);
    let edited = each_glyph(outlines, |glyph, contours| {
        let original = settle.signature(contours);
        let attempt = |strength: f64| {
            let edited = edit(glyph, contours, strength);
            let settled = if strength == 0.0 { Some(edited) } else { settle.mended(edited, original) };
            settled.map(|contours| (strength, contours))
        };
        STRENGTHS.into_iter().find_map(attempt)
    });
    let mut reduced = Vec::new();
    for (glyph, result) in edited {
        if let Some((strength, contours)) = result {
            outlines.replace(glyph, contours);
            if strength < 1.0 {
                reduced.push(outlines.names[glyph].clone());
            }
        }
    }
    if !reduced.is_empty() {
        let glyphs = listed(&reduced, LISTED);
        outlines.notes.push(format!("{label}: applied less strongly to keep these glyphs intact: {glyphs}."));
    }
}

pub fn listed(names: &[String], shown: usize) -> String {
    let start = names[..names.len().min(shown)].join(", ");
    if names.len() > shown { format!("{start}, and {} more", names.len() - shown) } else { start }
}

fn change_slant(outlines: &mut Outlines, degrees: f64) -> Result<(), CannotEdit> {
    let lean = (-degrees).to_radians().tan();
    // Leaning around the middle of lowercase letters keeps them centered in their space.
    let pivot = Proportions::of(outlines)?.x_height / 2.0;
    outlines.move_drawn(|point| point + ((point.y - pivot) * lean, 0.0));
    outlines.move_parts(|part| part.offset.x += part.offset.y * lean);
    outlines.move_anchors(move |_, point| point + ((point.y - pivot) * lean, 0.0));

    let before = outlines.header.fixed(POST, ITALIC_ANGLE).unwrap_or(0.0);
    let angle = before + degrees;
    outlines.header.set(POST, ITALIC_ANGLE, write_fonts::types::Fixed::from_f64(angle));
    let run = ot_round(1000.0 * (-angle).to_radians().tan()) as i16;
    let (rise, run) = if angle == 0.0 { (1, 0) } else { (1000, run) };
    outlines.header.set(HHEA, CARET_RISE, rise as i16);
    outlines.header.set(HHEA, CARET_RUN, run);
    Ok(())
}

fn round_outlines(outlines: &mut Outlines, corners: f64, terminals: f64) -> Result<(), CannotEdit> {
    let stem = Proportions::of(outlines)?.stem;
    edit_shapes(outlines, "Rounding", |_, contours, strength| {
        let round = |contour| rounding::round_corners(contour, stem, strength * corners, strength * terminals);
        contours.iter().map(round).collect()
    });
    Ok(())
}

fn change_tracking(outlines: &mut Outlines, amount: f64) {
    let extra = amount / 1000.0 * outlines.units_per_em;
    let shift = move |point| point + kurbo::Vec2::new(extra / 2.0, 0.0);
    outlines.move_drawn(shift);
    outlines.scale_advances(1.0, extra);
    outlines.move_anchors(move |_, point| shift(point));
}
