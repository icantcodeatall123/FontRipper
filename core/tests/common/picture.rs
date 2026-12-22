//! Draws reference images. The coverage of each pixel comes from `zeno`, which the measuring side does not use.

use std::io::Cursor;

use fontripper_core::catalog;
use image::{DynamicImage, GrayImage, ImageFormat};
use kurbo::{Affine, BezPath, Shape};
use skrifa::MetadataProvider;
use skrifa::instance::Size;
use skrifa::outline::DrawSettings;
use skrifa::outline::pen::PathStyle;

use super::Pen;

/// Uses every letter, because average width is defined over the whole alphabet.
pub const SPECIMEN: &str = "ABCDEFGHIJKLM\nNOPQRSTUVWXYZ\nabcdefghijklmn\nopqrstuvwxyz\nHann mini";

/// Black text on white, with capitals `cap` pixels tall. Axes that are not listed are at the regular style.
pub fn draw(id: &str, text: &str, cap: f64, axes: &[(&str, f64)]) -> GrayImage {
    let entry = catalog::entry(id).unwrap();
    let font = skrifa::FontRef::new(entry.font()).unwrap();
    let mut settings = entry.measured_at.clone();
    settings.extend(axes.iter().map(|(tag, value)| (tag.to_string(), *value)));
    let location = font.axes().location(settings.iter().map(|(tag, value)| (tag.as_str(), *value as f32)));
    let advances = font.glyph_metrics(Size::unscaled(), &location);
    let glyph = |c: char| font.charmap().map(c).unwrap();
    let outline = |c: char| {
        let mut pen = Pen::default();
        let settings = DrawSettings::unhinted(Size::unscaled(), &location).with_path_style(PathStyle::HarfBuzz);
        font.outline_glyphs().get(glyph(c)).unwrap().draw(settings, &mut pen).unwrap();
        pen.0
    };
    let scale = cap / outline('H').bounding_box().height();

    let mut page = BezPath::new();
    let mut width: f64 = 0.0;
    for (row, line) in text.lines().enumerate() {
        let (mut x, baseline) = (0.5 * cap, ((1.5 + 1.8 * row as f64) * cap).round());
        for c in line.chars() {
            let place = Affine::translate((x, baseline)) * Affine::scale_non_uniform(scale, -scale);
            page.extend(place * outline(c));
            x += scale * f64::from(advances.advance_width(glyph(c)).unwrap());
        }
        width = width.max(x);
    }
    let size = [width + 0.5 * cap, (1.8 * text.lines().count() as f64 + 0.8) * cap].map(|side| side.round() as u32);
    let mut coverage = vec![0; (size[0] * size[1]) as usize];
    zeno::Mask::new(page.to_svg().as_str()).size(size[0], size[1]).render_into(&mut coverage, None);
    GrayImage::from_raw(size[0], size[1], coverage.iter().map(|covered| 255 - covered).collect()).unwrap()
}

pub fn png(image: impl Into<DynamicImage>) -> Vec<u8> {
    let mut data = Cursor::new(Vec::new());
    image.into().write_to(&mut data, ImageFormat::Png).unwrap();
    data.into_inner()
}
