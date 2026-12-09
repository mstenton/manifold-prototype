//! Which faces exist. Start-up parses only the named files; scanning every
//! installed font costs more than the rest of the first frame (§1.2), so it
//! happens once, and only if some text needs a character those files lack.

use std::{error::Error, path::PathBuf};

use cosmic_text::{
    Attrs, Buffer, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics, Shaping, Wrap,
    fontdb,
};

const PRIMARY_FONT: &str = "/usr/share/fonts/noto/NotoSans-Regular.ttf";
/// Used where present. Providers and Core declare glyphs from the Nerd Font
/// private-use range, so the symbol face is the one that matters most.
const OPTIONAL_FONTS: [&str; 4] = [
    "/usr/share/fonts/TTF/SymbolsNerdFont-Regular.ttf",
    "/usr/share/fonts/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/noto/NotoSansSymbols2-Regular.ttf",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
];

pub(crate) struct Fonts {
    pub system: FontSystem,
    scanned: bool,
}

impl Fonts {
    pub(crate) fn named() -> Result<Self, Box<dyn Error>> {
        let primary = PathBuf::from(PRIMARY_FONT);
        if !primary.is_file() {
            return Err(format!("required primary font is absent: {}", primary.display()).into());
        }
        let mut db = fontdb::Database::new();
        db.load_font_file(primary)?;
        for path in OPTIONAL_FONTS {
            // Absence is not worth a warning: the scan below covers it.
            let _ = db.load_font_file(path);
        }
        Ok(Self {
            system: FontSystem::new_with_locale_and_db("en-US".to_string(), db),
            scanned: false,
        })
    }

    /// One shaped line, ellipsized if `max_width` is given. `tracking` is extra
    /// space after every letter, in ems.
    pub(crate) fn shape(
        &mut self,
        text: &str,
        size: f32,
        line_height: f32,
        max_width: Option<i32>,
        tracking: f32,
    ) -> Buffer {
        let buffer = self.shape_with_loaded(text, size, line_height, max_width, tracking);
        // Glyph 0 is "not defined": no loaded face has the character.
        let missing = buffer
            .layout_runs()
            .any(|run| run.glyphs.iter().any(|glyph| glyph.glyph_id == 0));
        if !missing || self.scanned {
            return buffer;
        }
        self.scanned = true;
        self.system.db_mut().load_system_fonts();
        self.shape_with_loaded(text, size, line_height, max_width, tracking)
    }

    fn shape_with_loaded(
        &mut self,
        text: &str,
        size: f32,
        line_height: f32,
        max_width: Option<i32>,
        tracking: f32,
    ) -> Buffer {
        let mut buffer = Buffer::new(&mut self.system, Metrics::new(size, line_height));
        buffer.set_wrap(Wrap::None);
        if let Some(width) = max_width {
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
            buffer.set_size(Some(width.max(0) as f32), None);
        }
        buffer.set_text(
            text,
            &Attrs::new().family(family(text)).letter_spacing(tracking),
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(&mut self.system, false);
        buffer
    }
}

/// Once system fonts are loaded, some map private-use codepoints to unrelated
/// shapes, so icons ask for the symbol face by name.
fn family(text: &str) -> Family<'static> {
    match text.chars().next() {
        Some('\u{e000}'..='\u{f8ff}') => Family::Name("Symbols Nerd Font"),
        _ => Family::Name("Noto Sans"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_use_glyphs_ask_for_the_symbol_face() {
        assert_eq!(family("\u{f001}"), Family::Name("Symbols Nerd Font"));
        assert_eq!(family("notes.txt"), Family::Name("Noto Sans"));
    }

    #[test]
    fn system_fonts_are_scanned_only_when_a_character_is_missing() {
        let mut fonts = Fonts::named().expect("the primary face is installed");
        let named = fonts.system.db().len();
        fonts.shape("notes.txt", 16.0, 22.0, None, 0.0);
        assert!(!fonts.scanned);
        assert_eq!(fonts.system.db().len(), named);

        // Noto Sans Regular has no Hebrew.
        fonts.shape("\u{5d0}", 16.0, 22.0, None, 0.0);
        assert!(fonts.scanned);
        assert!(fonts.system.db().len() > named);
    }
}
