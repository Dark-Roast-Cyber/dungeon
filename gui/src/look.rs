//! Colors and sizes. Calm greys with one green for what is chosen or runs; red and amber
//! only for what is wrong or waits. Every color has words beside it.

use rune::{Color, hex};
use rune_kit::{CheckboxColors, Kit, PaletteSeed, glyphs};

// The only spaces.
/// Between a line and the smaller one about it.
pub const HAIR: f32 = 2.0;
/// Between things that are read as one.
pub const TIGHT: f32 = 4.0;
/// Between neighbours: buttons, a dot and its word, a heading and its card.
pub const NEAR: f32 = 8.0;
/// Inside a card.
pub const INSET: f32 = 14.0;
/// Between the parts of a page or a dialog.
pub const GAP: f32 = 16.0;
/// Around a page, and between its sections.
pub const EDGE: f32 = 24.0;

/// The widest a page gets, for reading.
pub const READABLE: f32 = 720.0;
/// A field in a row, with its button.
pub const FIELD: f32 = 320.0;
/// The lowest row of a card, before text scaling.
pub const ROW: f32 = 56.0;
pub const SIDEBAR_ROW: f32 = 32.0;

pub fn kit(dark: bool) -> Kit {
    let mut kit = Kit::from_palette(if dark {
        PaletteSeed {
            bg: color("#18191a"),
            fg: color("#ececea"),
            accent: color("#4fb286"),
        }
    } else {
        PaletteSeed {
            bg: color("#ffffff"),
            fg: color("#1d1f1e"),
            accent: color("#1f7a54"),
        }
    });
    // The derived ones are hard to read at small sizes.
    kit.c.text_muted = color(if dark { "#b4b6b4" } else { "#565a58" });
    kit.c.text_faint = color(if dark { "#969996" } else { "#6b6f6d" });
    // Flat: the derived sheen on buttons looks dirty on white.
    kit.c.depth_top = Color::TRANSPARENT;
    kit.c.depth_bottom = Color::TRANSPARENT;
    // The derived ones make a switch look black, and a ticked box look empty.
    (kit.c.knob, kit.c.knob_on) = (Color::WHITE, Color::WHITE);
    kit.metrics.checkbox = Some(CheckboxColors {
        fill: kit.c.bg_accent,
        border: kit.c.bg_accent,
        mark: if dark { kit.c.bg_base } else { Color::WHITE },
        ..CheckboxColors::kit(&kit)
    });
    kit.glyph.triangle_right = &glyphs::CHEVRON_RIGHT;
    kit
}

fn color(value: &str) -> Color {
    hex(value).expect("a literal color")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_stand_out_in_both_themes() {
        for dark in [false, true] {
            let c = kit(dark).c;
            let words = [
                c.text_base,
                c.text_muted,
                c.text_faint,
                c.text_accent,
                c.success.fg,
                c.warning.fg,
                c.danger.fg,
            ];
            for (at, word) in words.into_iter().enumerate() {
                for ground in [c.bg_base, c.layer_01] {
                    let contrast = word.contrast(ground);
                    assert!(contrast >= 4.5, "dark {dark}, word {at}: {contrast}");
                }
            }
        }
    }
}
