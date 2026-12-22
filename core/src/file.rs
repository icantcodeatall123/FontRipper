//! Puts a font file together from new tables and the ones that did not change.

use write_fonts::FontBuilder;
use write_fonts::read::{FontRef, ReadError, TableProvider};
use write_fonts::types::Tag;

use crate::error::Result;
use crate::glyphs::Tables;
use crate::header::{HEAD, LOCA_FORMAT, Patch, Patches};

/// PUSHW 511, SCANCTRL, PUSHB 4, SCANTYPE: stops thin strokes from vanishing at small sizes in fonts without hints.
const DROPOUT_ONLY: [u8; 7] = [0xB8, 0x01, 0xFF, 0x85, 0xB0, 0x04, 0x8D];
/// Version 1, one range that covers every size, with smoothing and grid fitting on.
const SMOOTH_AT_EVERY_SIZE: [u8; 8] = [0, 1, 0, 1, 0xFF, 0xFF, 0, 15];

/// Hints refer to point numbers and stem widths that no longer exist once outlines change. A signature is void too.
const VOID: [&[u8; 4]; 6] = [b"DSIG", b"LTSH", b"VDMX", b"cvt ", b"fpgm", b"hdmx"];

pub fn add_outlines(builder: &mut FontBuilder, outlines: Tables) {
    builder.add_raw(Tag::new(b"glyf"), outlines.glyf);
    builder.add_raw(Tag::new(b"loca"), outlines.loca);
    builder.add_raw(Tag::new(b"hmtx"), outlines.horizontal.table);
    if let Some(vertical) = outlines.vertical {
        builder.add_raw(Tag::new(b"vmtx"), vertical.table);
    }
    builder.add_raw(Tag::new(b"prep"), DROPOUT_ONLY.to_vec());
    builder.add_raw(Tag::new(b"gasp"), SMOOTH_AT_EVERY_SIZE.to_vec());
}

pub fn add_header_tables(builder: &mut FontBuilder, patches: Patches) {
    for Patch { tag, bytes } in patches.into_tables() {
        builder.add_raw(tag, bytes);
    }
}

/// Copies every table that is not already in the builder, except the ones that editing makes void.
pub fn copy_rest(builder: &mut FontBuilder, font: &FontRef, except: &[&[u8; 4]]) -> Result<()> {
    for record in font.table_directory().table_records() {
        let tag = record.tag();
        let dropped = VOID.iter().chain(except).any(|dropped| Tag::new(dropped) == tag);
        if !dropped && !builder.contains(tag) {
            let table = font.table_data(tag).ok_or(ReadError::OutOfBounds)?;
            builder.add_raw(tag, table.as_bytes().to_vec());
        }
    }
    Ok(())
}

/// Stores glyph positions as 32-bit numbers. WOFF2 leaves them out and browsers rebuild them, but the rebuilt glyphs can
/// be larger than 16-bit positions can reach. The `ttf2woff2` documentation describes this problem.
pub fn with_long_offsets(data: &[u8]) -> Result<Vec<u8>> {
    let font = FontRef::new(data)?;
    let loca = font.loca(None)?;
    let offsets = (0..=loca.len()).map(|index| loca.get_raw(index).ok_or(ReadError::OutOfBounds));
    let offsets: Vec<u32> = offsets.collect::<std::result::Result<_, _>>()?;
    let mut patches = Patches::new(&font)?;
    patches.set(HEAD, LOCA_FORMAT, 1_u16);
    let mut builder = FontBuilder::new();
    builder.add_raw(Tag::new(b"loca"), offsets.into_iter().flat_map(u32::to_be_bytes).collect::<Vec<u8>>());
    add_header_tables(&mut builder, patches);
    copy_rest(&mut builder, &font, &[])?;
    Ok(builder.build())
}
