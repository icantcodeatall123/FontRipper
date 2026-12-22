//! Joins overlapping outline pieces into single shapes.

use kurbo::{BezPath, Shape};
use linesweeper::{BinaryOp, FillRule, binary_op};
use write_fonts::FontBuilder;
use write_fonts::read::{FontRef, TableProvider};
use write_fonts::tables::glyf::{Glyph, SimpleGlyph};

use crate::error::{Result, optional};
use crate::file::{add_header_tables, add_outlines, copy_rest};
use crate::glyphs::{assemble, load, offset_placement, resolve_point_anchors, sizes};
use crate::header::Patches;
use crate::layout::settle_points;
use crate::outline::{Contour, from_path, to_path};

/// Merging moves points by far less than this many square units, and an overlap this small cannot be seen.
const SAME_AREA: f64 = 0.01;
/// Scaling and rounding a part can make it cross itself by a fraction of a unit, which is no reason to give up the
/// reference to it.
const SAME_COMPOSITE_AREA: f64 = 1.0;

#[derive(Debug, thiserror::Error)]
#[error("The outline could not be merged: {0}")]
pub struct MergeError(#[from] linesweeper::Error);

/// Returns contours that never cross, with outer edges clockwise and counters counterclockwise, as TrueType expects.
///
/// `i_curve` handled the same outlines correctly too, but changed more points on glyphs that had nothing to merge.
pub fn merge_overlaps(path: &BezPath) -> std::result::Result<BezPath, MergeError> {
    filled(path, FillRule::NonZero)
}

/// The contours around everything that a fill rule counts as inside.
pub fn filled(path: &BezPath, rule: FillRule) -> std::result::Result<BezPath, MergeError> {
    let merged = binary_op(path, &BezPath::new(), rule, BinaryOp::Union)?;
    let mut joined = BezPath::new();
    for contour in merged.contours() {
        joined.extend(contour.path.elements().iter().copied());
    }
    Ok(clockwise(joined))
}

/// `merge_overlaps` for contours.
pub fn merged(contours: &[Contour]) -> std::result::Result<Vec<Contour>, MergeError> {
    Ok(from_path(&merge_overlaps(&to_path(contours))?))
}

fn clockwise(path: BezPath) -> BezPath {
    if path.area() > 0.0 { path.reverse_subpaths() } else { path }
}

/// Merges every glyph of a static font and drops its hints. Glyphs without overlaps lose only points that make no
/// difference, and glyphs built from parts stay that way unless the parts overlap.
///
/// Variable fonts build letters from overlapping pieces, which edits would thin or round separately.
pub fn merge_font(data: &[u8]) -> Result<Vec<u8>> {
    let font = FontRef::new(data)?;
    let mut placed = load(&font)?;
    let points = resolve_point_anchors(&mut placed)?;
    let sizes = sizes(&placed);
    let mut paths = vec![BezPath::new(); placed.len()];

    let mut order: Vec<usize> = (0..placed.len()).collect();
    // Parts come before the glyphs that use them, so that a composite is judged by its finished parts.
    order.sort_by_key(|&index| sizes[index].depth);
    for index in order {
        let glyph = &mut placed[index].glyph;
        paths[index] = path_of(glyph, &paths)?;
        merge_glyph(glyph, &mut paths[index]);
    }

    let outlines = assemble(placed, optional(font.vmtx())?.is_some())?;
    let mut patches = Patches::new(&font)?;
    patches.set_extents(&outlines);
    let mut builder = FontBuilder::new();
    settle_points(&font, &mut builder, |glyph, point| {
        points.get(glyph.to_u32() as usize)?.get(usize::from(point)).map(|&(x, _)| x)
    })?;
    add_outlines(&mut builder, outlines);
    add_header_tables(&mut builder, patches);
    copy_rest(&mut builder, &font, &[])?;
    Ok(builder.build())
}

fn path_of(glyph: &Glyph, parts: &[BezPath]) -> Result<BezPath> {
    let mut path = BezPath::new();
    match glyph {
        Glyph::Empty => {}
        Glyph::Simple(glyph) => glyph.contours.iter().for_each(|contour| Contour::read(contour).draw(&mut path)),
        Glyph::Composite(glyph) => {
            for component in glyph.components() {
                let part = offset_placement(component)? * parts[component.glyph.to_u32() as usize].clone();
                // Mirrored parts run the other way around and would cancel out whatever they overlap.
                path.extend(clockwise(part));
            }
        }
    }
    Ok(path)
}

/// If merging fails, the glyph stays as it is, and the checks before export report its overlaps.
fn merge_glyph(glyph: &mut Glyph, path: &mut BezPath) {
    if let Glyph::Composite(glyph) = glyph
        && glyph.components().len() == 1
    {
        return;
    }
    let Ok(merged) = merge_overlaps(path) else {
        return;
    };
    // Overlaps count twice in the area of the original, so an equal area means that there were none.
    let allowed = if matches!(glyph, Glyph::Composite(_)) { SAME_COMPOSITE_AREA } else { SAME_AREA };
    let had_overlaps = (merged.area() - path.area()).abs() > allowed;
    // Edits would pull apart pieces that meet edge to edge.
    let pieces = |path: &BezPath| path.subpaths().filter(|contour| contour.area() < 0.0).count();
    let to_merge = had_overlaps || matches!(glyph, Glyph::Simple(_)) && pieces(&merged) < pieces(path);
    let contours: Vec<Contour> = match glyph {
        Glyph::Empty => return,
        Glyph::Composite(glyph) if !to_merge => {
            glyph.components_mut().iter_mut().for_each(|component| component.flags.overlap_compound = false);
            return;
        }
        Glyph::Simple(glyph) if !to_merge => {
            glyph.contours.iter().map(|contour| Contour::read(contour).without_spare_points()).collect()
        }
        _ => from_path(&merged),
    };
    let contours: Vec<Contour> = contours.iter().filter_map(Contour::rounded).collect();
    *path = to_path(&contours);
    *glyph = simple_glyph(&contours);
}

pub fn simple_glyph(contours: &[Contour]) -> Glyph {
    let contours: Vec<_> = contours.iter().filter_map(Contour::stored).collect();
    if contours.is_empty() { Glyph::Empty } else { Glyph::Simple(SimpleGlyph { contours, ..Default::default() }) }
}
