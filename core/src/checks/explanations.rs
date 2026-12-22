//! Plain-language versions of the Fontspector checks that the catalog fonts and their edits run into.

/// Returns a title and a description. Checks without an entry show Fontspector's own words.
pub fn explain(check: &str) -> Option<(&'static str, &'static str)> {
    let explanation = match check {
        "alt_caron" => {
            ("Caron accents", "The caron on letters such as ď and ľ may not have its usual comma-like form.")
        }
        "base_has_width" => {
            ("Characters without width", "Some characters that should take up space have a width of zero.")
        }
        "case_mapping" => ("Missing case pairs", "Some letters lack their uppercase or lowercase partner."),
        "cmap/format_12" => ("Character lists differ", "The font's two character lists do not match exactly."),
        "contour_count" => {
            ("Unusual number of outlines", "Some letters have more or fewer outlines than most fonts do.")
        }
        "dsig" => ("Old signature", "The font has an empty digital signature that only old software needs."),
        "empty_letters" => ("Empty letters", "Some letters have no drawing."),
        "family/win_ascent_and_descent" => ("Clipping on Windows", "Tall glyphs may be cut off on Windows."),
        "file_size" => ("Large file", "The font file is large, which can slow down web pages."),
        "fontdata_namecheck" => ("Name in use", "Another font may already use this name."),
        "gpos_kerning_info" => ("No kerning", "The font has no kerning, so some letter pairs may look too far apart."),
        "legacy_accents" => {
            ("Old-style accents", "Some accented letters use the standalone accents instead of combining ones.")
        }
        "ligature_carets" => ("Cursor in ligatures", "The text cursor can't stop inside ligatures such as “fi”."),
        "mandatory_glyphs" => {
            ("Missing-character box", "The glyph that stands in for missing characters is blank or misplaced.")
        }
        "math_signs_width" => ("Math sign widths", "Math signs have different widths, so formulas may not line up."),
        "missing_small_caps_glyphs" => ("Incomplete small capitals", "Some letters have no small capital form."),
        "name/family_and_style_max_length" => {
            ("Long font name", "The family and style names may be too long for some apps.")
        }
        "name/italic_names" => ("Italic naming", "The name records for an italic style are inconsistent."),
        "name/repeating_characters" => {
            ("Repeated characters in a name", "A name inside the font has doubled spaces or other repeated characters.")
        }
        "nested_components" => {
            ("Nested parts", "Some glyphs reuse a glyph that itself reuses another. Some printers fail on this.")
        }
        "no_mac_entries" => ("Old Mac names", "The font has name records in an outdated Mac format."),
        "opentype/caret_slope" => ("Cursor angle", "The text cursor's angle does not match the slant of the letters."),
        "opentype/italic_angle" => ("Italic angle", "The slant recorded in the font does not match its style."),
        "opentype/fsselection" => ("Style flags", "The font's bold and italic flags do not match its style name."),
        "opentype/fsselection_wws" => {
            ("Style grouping", "Some apps may not group the styles of this family as expected.")
        }
        "opentype/GDEF_mark_chars" => ("Accent labels", "Some accents are not labeled as accents."),
        "opentype/GDEF_non_mark_chars" => ("Accent labels", "Some characters are labeled as accents but are not."),
        "opentype/GDEF_spacing_marks" => ("Accents with width", "Some accents take up space of their own."),
        "opentype/mac_style" => ("Style flags", "The font's bold and italic flags do not match its style name."),
        "opentype/monospace" => ("Monospace settings", "The font's monospace settings do not match its letter widths."),
        "opentype/points_out_of_bounds" => {
            ("Points outside the glyph", "Some curve handles lie outside the glyph's box.")
        }
        "opentype/slant_direction" => {
            ("Slant direction", "The letters lean the other way from what the font declares.")
        }
        "opentype/xavgcharwidth" => ("Average width", "The recorded average letter width is wrong."),
        "rupee" => ("No rupee sign", "The font has no Indian rupee sign (₹)."),
        "smart_dropout" => ("Thin strokes at small sizes", "Thin strokes may vanish at small sizes on Windows."),
        "soft_hyphen" => ("Soft hyphen", "The font draws a character that should stay invisible."),
        "STAT_in_statics" => ("Leftover style table", "The font still lists variable-font styles."),
        "stylisticset_description" => ("Unnamed style sets", "Some alternate letter sets have no name in app menus."),
        "tabular_kerning" => {
            ("Kerned figures", "Same-width figures have kerning, so columns of numbers may not line up.")
        }
        "transformed_components" => ("Rotated or scaled parts", "Some glyphs reuse a rotated or scaled glyph."),
        "typoascender_exceeds_Agrave" => ("Tight line height", "Accented capitals reach above the line height."),
        "unreachable_glyphs" => ("Unused glyphs", "Some glyphs can't be reached by typing or by any font feature."),
        "valid_glyphnames" => ("Long glyph names", "Some glyph names are too long for older software."),
        _ => return None,
    };
    Some(explanation)
}
