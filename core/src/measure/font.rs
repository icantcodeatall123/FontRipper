//! Style measurements taken from a font's own outlines, relative to its cap height.

use std::collections::BTreeMap;

use kurbo::{Affine, BezPath, Shape};
use serde::{Deserialize, Serialize};
use skrifa::instance::{Location, Size};
use skrifa::outline::pen::PathStyle;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

use super::letter;
use super::shape::{Drawing, Letter};
use crate::error::FontError;

#[derive(Debug, thiserror::Error)]
pub enum CannotMeasure {
    #[error("The letter \"{0}\" is missing or empty.")]
    Missing(char),
    #[error("A basic Latin letter has an unexpected shape.")]
    Unexpected,
    #[error(transparent)]
    Font(#[from] FontError),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StyleMeasurements {
    pub x_height_ratio: f64,
    pub ascender_ratio: f64,
    pub descender_ratio: f64,
    pub vertical_stem: f64,
    pub horizontal_stem: f64,
    pub contrast: f64,
    pub average_width: f64,
    pub slant_degrees: f64,
    pub spacing: f64,
    pub corner_roundness: f64,
    pub has_serifs: bool,
}

/// Axes that are not listed stay at their defaults.
pub fn measure_font(data: &[u8], location: &BTreeMap<String, f64>) -> Result<StyleMeasurements, CannotMeasure> {
    let font = FontRef::new(data).map_err(FontError::from)?;
    let settings = location.iter().map(|(tag, value)| (tag.as_str(), *value as f32));
    let mut letters = Letters { location: font.axes().location(settings), font, baseline: 0.0, slant: 0.0 };
    // Rounded designs let stems overshoot y=0. An image only shows where the stems end, so the baseline is the foot of
    // the H rather than the font's origin.
    let bounds = |drawing: &Drawing| drawing.bounds().ok_or(CannotMeasure::Unexpected);
    letters.baseline = bounds(&letters.drawing('H')?)?.y0;
    let cap = bounds(&letters.drawing('H')?)?.y1;
    letters.slant = required(letter::slant(&letters.drawing('H')?, cap))?;

    let h = letters.drawing('H')?.upright(letters.slant);
    let o = letters.drawing('o')?.upright(letters.slant);
    let mut total_width = 0.0;
    for c in ('a'..='z').chain('A'..='Z') {
        total_width += letters.ink_width(c)?;
    }
    Ok(StyleMeasurements {
        x_height_ratio: bounds(&letters.drawing('x')?)?.y1 / cap,
        ascender_ratio: bounds(&letters.drawing('d')?)?.y1 / cap,
        descender_ratio: -bounds(&letters.drawing('p')?)?.y0 / cap,
        vertical_stem: required(letter::stem_width(&h, cap))? / cap,
        horizontal_stem: required(letter::bar_thickness(&h, 0.5))? / cap,
        contrast: required(letter::stroke_contrast(&o))?,
        average_width: total_width / 52.0 / cap,
        slant_degrees: letters.slant,
        spacing: (letters.advance('n')? - letters.ink_width('n')?) / cap,
        corner_roundness: required(letter::corner_roundness(&h, cap))?,
        has_serifs: required(letter::has_serif(&h, cap))?,
    })
}

fn required<T>(value: Option<T>) -> Result<T, CannotMeasure> {
    value.ok_or(CannotMeasure::Unexpected)
}

struct Letters<'a> {
    font: FontRef<'a>,
    location: Location,
    baseline: f64,
    slant: f64,
}

impl Letters<'_> {
    fn path(&self, c: char) -> Result<BezPath, CannotMeasure> {
        let missing = || CannotMeasure::Missing(c);
        let glyph = self.font.charmap().map(c).ok_or_else(missing)?;
        let outline = self.font.outline_glyphs().get(glyph).ok_or_else(missing)?;
        let mut pen = Pen::default();
        // The other path style rounds points to whole units, which hides small changes along an axis.
        let settings = DrawSettings::unhinted(Size::unscaled(), &self.location).with_path_style(PathStyle::HarfBuzz);
        outline.draw(settings, &mut pen).map_err(|_| missing())?;
        if pen.0.elements().is_empty() { Err(missing()) } else { Ok(Affine::translate((0.0, -self.baseline)) * pen.0) }
    }

    fn drawing(&self, c: char) -> Result<Drawing, CannotMeasure> {
        Ok(Drawing::new(&self.path(c)?))
    }

    fn ink_width(&self, c: char) -> Result<f64, CannotMeasure> {
        let upright = Affine::skew(-self.slant.to_radians().tan(), 0.0);
        Ok((upright * self.path(c)?).bounding_box().width())
    }

    fn advance(&self, c: char) -> Result<f64, CannotMeasure> {
        let glyph = self.font.charmap().map(c).ok_or(CannotMeasure::Missing(c))?;
        let advances = self.font.glyph_metrics(Size::unscaled(), &self.location);
        advances.advance_width(glyph).map(f64::from).ok_or(CannotMeasure::Missing(c))
    }
}

#[derive(Default)]
struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to((f64::from(cx), f64::from(cy)), (f64::from(x), f64::from(y)));
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let [a, b, end] = [(ax, ay), (bx, by), (x, y)].map(|(x, y)| (f64::from(x), f64::from(y)));
        self.0.curve_to(a, b, end);
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}
