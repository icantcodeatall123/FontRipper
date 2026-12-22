//! An editable copy of a static font's outlines, spacing, and anchor positions.
//!
//! Coordinates stay fractional until `write`, so several edits in a row do not add up rounding errors.

use std::collections::BTreeMap;

use kurbo::{Affine, BezPath, Point, Rect, Vec2};
use skrifa::MetadataProvider;
use write_fonts::FontBuilder;
use write_fonts::read::tables::glyf::Anchor;
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::tables::glyf::{Component, ComponentFlags, CompositeGlyph, Glyph, Transform};
use write_fonts::types::GlyphId;

use crate::error::{Result, optional, ot_round};
use crate::file::{add_header_tables, add_outlines, copy_rest};
use crate::glyphs::{Placed, assemble, load, offset_placement};
use crate::header::Patches;
use crate::layout::follow_outlines;
use crate::merge::{merged, simple_glyph};
use crate::names::glyph_names;
use crate::outline::{Contour, bounds, from_path, to_path};

pub const FIXED_PITCH_SAMPLE: &str = "ilmwWMA.";
/// Area in square units that rounding can add to or take from parts that only just touch.
const TOUCHING: f64 = 1.0;

/// A reference to another glyph. References that scale or rotate are drawn out instead.
#[derive(Clone, Debug)]
pub struct Part {
    pub glyph: usize,
    pub offset: Vec2,
    use_metrics: bool,
}

#[derive(Clone, Debug)]
pub enum Shape {
    Drawn {
        contours: Vec<Contour>,
        /// How the base font draws filled shapes. Editing assumes clockwise, and `write` restores the original.
        counterclockwise: bool,
    },
    Built(Vec<Part>),
}

impl Shape {
    pub fn empty() -> Self {
        Self::Drawn { contours: Vec::new(), counterclockwise: false }
    }

    fn drawn(contours: Vec<Contour>) -> Self {
        let counterclockwise = contours.iter().map(Contour::area).sum::<f64>() < 0.0;
        let contours = if counterclockwise { contours.iter().map(Contour::reversed).collect() } else { contours };
        Self::Drawn { contours, counterclockwise }
    }

    /// Nothing for glyphs that are built from parts.
    pub fn contours(&self) -> &[Contour] {
        match self {
            Self::Drawn { contours, .. } => contours,
            Self::Built(_) => &[],
        }
    }

    /// Nothing for glyphs that are drawn.
    pub fn parts(&self) -> &[Part] {
        match self {
            Self::Built(parts) => parts,
            Self::Drawn { .. } => &[],
        }
    }
}

type Move = Box<dyn Fn(usize, Point) -> Point>;

pub struct Outlines<'a> {
    pub font: FontRef<'a>,
    pub shapes: Vec<Shape>,
    pub advances: Vec<f64>,
    pub characters: BTreeMap<char, usize>,
    pub names: Vec<String>,
    pub units_per_em: f64,
    pub fixed_pitch: bool,
    /// Font-wide numbers that edits change.
    pub header: Patches,
    /// What the user should know about glyphs that could not take an edit at full strength.
    pub notes: Vec<String>,
    /// Where each advance starts, which is not always at 0.
    starts: Vec<f64>,
    /// The top and bottom of each vertical advance.
    vertical: Vec<[f64; 2]>,
    /// Every change to the positions of anchors, in order.
    moves: Vec<Move>,
    kerning: f64,
}

impl<'a> Outlines<'a> {
    pub fn read(data: &'a [u8]) -> Result<Self> {
        let font = FontRef::new(data)?;
        let placed = load(&font)?;
        let shapes = (0..placed.len()).map(|index| read_shape(&placed, index)).collect::<Result<_>>()?;
        let characters: BTreeMap<char, usize> = font
            .charmap()
            .mappings()
            .filter_map(|(code, glyph)| Some((char::from_u32(code)?, glyph.to_u32() as usize)))
            .filter(|&(_, glyph)| glyph < placed.len())
            .collect();
        let advances: Vec<f64> = placed.iter().map(|entry| entry.edges[1] - entry.edges[0]).collect();
        let sample = FIXED_PITCH_SAMPLE.chars().filter_map(|c| characters.get(&c)).map(|&glyph| advances[glyph]);
        let sample: Vec<f64> = sample.collect();
        let mut outlines = Self {
            shapes,
            fixed_pitch: !sample.is_empty() && sample.iter().all(|&advance| advance == sample[0]),
            names: glyph_names(&font)?,
            units_per_em: font.head()?.units_per_em().into(),
            header: Patches::new(&font)?,
            notes: Vec::new(),
            starts: placed.iter().map(|entry| entry.edges[0]).collect(),
            vertical: placed.iter().map(|entry| [entry.edges[2], entry.edges[3]]).collect(),
            moves: Vec::new(),
            kerning: 1.0,
            font,
            advances,
            characters,
        };
        outlines.merge_touching_parts();
        Ok(outlines)
    }

    /// Some fonts attach cedillas and horns edge to edge. Editing the pieces separately would pull them apart.
    pub fn merge_touching_parts(&mut self) {
        for index in 0..self.shapes.len() {
            let parts = self.shapes[index].parts();
            let boxes: Vec<Rect> =
                parts.iter().filter_map(|part| Some(self.bounds(part.glyph)? + part.offset)).collect();
            let meet = |a: &Rect, b: &Rect| a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1;
            if !boxes.iter().enumerate().any(|(at, a)| boxes[at + 1..].iter().any(|b| meet(a, b))) {
                continue;
            }
            let contours = self.contours(index);
            let Ok(merged) = merged(&contours) else {
                continue;
            };
            let area = |contours: &[Contour]| contours.iter().map(Contour::area).sum::<f64>();
            if merged.len() < contours.len() || (area(&contours) - area(&merged)).abs() > TOUCHING {
                let backward =
                    |part: &Part| matches!(self.shapes[part.glyph], Shape::Drawn { counterclockwise: true, .. });
                let counterclockwise = parts.iter().any(backward);
                self.shapes[index] = Shape::Drawn { contours: merged, counterclockwise };
            }
        }
    }

    /// The contours of a glyph with its parts in place.
    pub fn contours(&self, glyph: usize) -> Vec<Contour> {
        match &self.shapes[glyph] {
            Shape::Drawn { contours, .. } => contours.clone(),
            Shape::Built(parts) => {
                let placed = |part: &Part| {
                    let offset = part.offset;
                    let contours = self.shapes[part.glyph].contours().iter();
                    contours.map(|contour| contour.map(|point| point + offset)).collect::<Vec<_>>()
                };
                parts.iter().flat_map(placed).collect()
            }
        }
    }

    pub fn bounds(&self, glyph: usize) -> Option<Rect> {
        bounds(&self.contours(glyph))
    }

    /// Drawn glyphs with something in them.
    pub fn simple(&self) -> impl Iterator<Item = (usize, &[Contour])> {
        self.shapes.iter().map(Shape::contours).enumerate().filter(|(_, contours)| !contours.is_empty())
    }

    pub fn replace(&mut self, glyph: usize, new: Vec<Contour>) {
        if let Shape::Drawn { contours, .. } = &mut self.shapes[glyph] {
            *contours = new;
        }
    }

    pub fn move_parts(&mut self, mut change: impl FnMut(&mut Part)) {
        for shape in &mut self.shapes {
            if let Shape::Built(parts) = shape {
                parts.iter_mut().for_each(&mut change);
            }
        }
    }

    pub fn move_drawn(&mut self, place: impl Fn(Point) -> Point) {
        for shape in &mut self.shapes {
            if let Shape::Drawn { contours, .. } = shape {
                contours.iter_mut().for_each(|contour| *contour = contour.map(&place));
            }
        }
    }

    pub fn move_anchors(&mut self, place: impl Fn(usize, Point) -> Point + 'static) {
        self.moves.push(Box::new(place));
    }

    pub fn scale_advances(&mut self, scale: f64, extra: f64) {
        for (advance, start) in self.advances.iter_mut().zip(&mut self.starts) {
            *start *= scale;
            // Combining marks have no width of their own and must keep none.
            if *advance != 0.0 {
                // Tight tracking would otherwise leave thin spaces and fraction bars without any width.
                *advance = (scale * *advance / 2.0).max(scale * *advance + extra);
            }
        }
    }

    pub fn scale_kerning(&mut self, scale: f64) {
        self.kerning *= scale;
    }

    pub fn write(self) -> Result<Vec<u8>> {
        let mut placed = Vec::with_capacity(self.shapes.len());
        for (index, shape) in self.shapes.iter().enumerate() {
            let glyph = match shape {
                Shape::Built(parts) => built_glyph(parts)?,
                Shape::Drawn { contours, counterclockwise: false } => simple_glyph(contours),
                Shape::Drawn { contours, counterclockwise: true } => {
                    simple_glyph(&contours.iter().map(Contour::reversed).collect::<Vec<_>>())
                }
            };
            let (start, [top, bottom]) = (ot_round(self.starts[index]), self.vertical[index]);
            placed.push(Placed { glyph, edges: [start, start + self.advances[index], top, bottom] });
        }
        let outlines = assemble(placed, optional(self.font.vmtx())?.is_some())?;

        let mut header = self.header;
        header.set_extents(&outlines);
        let mut builder = FontBuilder::new();
        if !self.moves.is_empty() {
            let place = |glyph: GlyphId, x: f64, y: f64| {
                let glyph = glyph.to_u32() as usize;
                self.moves.iter().fold(Point::new(x, y), |point, place| place(glyph, point)).into()
            };
            follow_outlines(&self.font, &place, self.kerning, &mut builder)?;
        }
        add_outlines(&mut builder, outlines);
        add_header_tables(&mut builder, header);
        copy_rest(&mut builder, &self.font, &[])?;
        Ok(builder.build())
    }
}

fn read_shape(placed: &[Placed], index: usize) -> Result<Shape> {
    Ok(match &placed[index].glyph {
        Glyph::Empty => Shape::empty(),
        Glyph::Simple(glyph) => {
            // Some fonts keep one-point contours as anchors. They draw nothing.
            Shape::drawn(glyph.contours.iter().filter_map(|contour| Contour::read(contour).rounded()).collect())
        }
        Glyph::Composite(_) => match read_parts(placed, index) {
            Some(parts) => Shape::Built(parts),
            None => {
                let mut path = BezPath::new();
                draw(placed, index, Affine::IDENTITY, &mut path)?;
                let contours = from_path(&path);
                // Mirrored parts run the other way around, which edits would mistake for counters.
                Shape::drawn(merged(&contours).unwrap_or(contours))
            }
        },
    })
}

/// Flattens references to references. Returns `None` if any part cannot be expressed as a plain offset.
fn read_parts(placed: &[Placed], index: usize) -> Option<Vec<Part>> {
    let Glyph::Composite(glyph) = &placed[index].glyph else {
        return None;
    };
    let mut parts = Vec::new();
    for component in glyph.components() {
        let Anchor::Offset { x, y } = component.anchor else {
            return None;
        };
        if component.transform != Transform::default() {
            return None;
        }
        let offset = Vec2::new(x.into(), y.into());
        let (part, use_metrics) = (component.glyph.to_u32() as usize, component.flags.use_my_metrics);
        if let Glyph::Composite(_) = placed[part].glyph {
            parts.extend(read_parts(placed, part)?.into_iter().map(|nested| Part {
                offset: nested.offset + offset,
                use_metrics: nested.use_metrics && use_metrics,
                ..nested
            }));
        } else {
            parts.push(Part { glyph: part, offset, use_metrics });
        }
    }
    Some(parts)
}

/// Draws a glyph with its parts in place, exactly as the font has them. Call after `resolve_point_anchors`.
pub fn draw(placed: &[Placed], index: usize, place: Affine, path: &mut BezPath) -> Result<()> {
    match &placed[index].glyph {
        Glyph::Empty => {}
        Glyph::Simple(glyph) => {
            let contours: Vec<Contour> = glyph.contours.iter().map(Contour::read).collect();
            path.extend(place * to_path(&contours));
        }
        Glyph::Composite(glyph) => {
            for component in glyph.components() {
                draw(placed, component.glyph.to_u32() as usize, place * offset_placement(component)?, path)?;
            }
        }
    }
    Ok(())
}

fn built_glyph(parts: &[Part]) -> Result<Glyph> {
    let components = parts.iter().map(|part| {
        let anchor = Anchor::Offset { x: ot_round(part.offset.x) as i16, y: ot_round(part.offset.y) as i16 };
        // Rounding offsets to the pixel grid is what every catalog font already asks for.
        let flags = ComponentFlags { round_xy_to_grid: true, use_my_metrics: part.use_metrics, ..Default::default() };
        let component = Component::new(GlyphId::new(part.glyph as u32), anchor, Transform::default(), flags);
        (component, Rect::ZERO.into())
    });
    Ok(CompositeGlyph::try_from_iter(components).map_or(Glyph::Empty, Glyph::Composite))
}
