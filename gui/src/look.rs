//! Colors and sizes. Greys, and the blue of the icon for the one thing to press, what is chosen
//! and the charts. Green runs, amber waits, red is wrong, and each has words beside it. Lists
//! are rows on the page with a line between them, not boxes: only what was printed, what is
//! typed and what needs an answer has an edge around it.

use rune::{Color, hex};
use rune_kit::{CheckboxColors, Kit, PaletteSeed, glyphs};

// The only spaces.
/// Between a line and the smaller one about it.
pub const HAIR: f32 = 2.0;
/// Between things that are read as one.
pub const TIGHT: f32 = 4.0;
/// Between neighbours: buttons, a dot and its word, a heading and its card.
pub const NEAR: f32 = 8.0;
/// Inside a box.
pub const INSET: f32 = 14.0;
/// Between the parts of a page or a dialog.
pub const GAP: f32 = 16.0;
/// Around a page, and between its sections.
pub const EDGE: f32 = 24.0;

/// The widest a page gets, for reading.
pub const READABLE: f32 = 760.0;
/// A field in a row, with its button.
pub const FIELD: f32 = 320.0;
/// The lowest row of a list, before text scaling.
pub const ROW: f32 = 48.0;
pub const SIDEBAR_ROW: f32 = 32.0;

/// The icon's two colors: behind the castle, and the castle.
pub fn icon() -> [Color; 2] {
    [color("#16303a"), color("#5fd3e6")]
}

pub fn kit(dark: bool) -> Kit {
    let mut kit = Kit::from_palette(if dark {
        PaletteSeed {
            bg: color("#14181a"),
            fg: color("#e8ecec"),
            accent: color("#5fd3e6"),
        }
    } else {
        PaletteSeed {
            bg: color("#ffffff"),
            fg: color("#16211f"),
            accent: color("#0f6c80"),
        }
    });
    // The derived ones are hard to read at small sizes.
    kit.c.text_muted = color(if dark { "#aeb7b9" } else { "#4f5a5d" });
    kit.c.text_faint = color(if dark { "#8f9a9d" } else { "#657175" });
    // The derived ones are as blue as the accent.
    (kit.c.layer_01, kit.c.bg_deep) = if dark {
        (color("#1b2022"), color("#101315"))
    } else {
        (color("#f6f7f7"), color("#f6f7f7"))
    };
    (kit.c.border_weak, kit.c.border_base) = if dark {
        (color("#2a3134"), color("#353e41"))
    } else {
        (color("#e4e8e8"), color("#d3d9da"))
    };
    // Flat: the derived sheen on buttons looks dirty on white.
    kit.c.depth_top = Color::TRANSPARENT;
    kit.c.depth_bottom = Color::TRANSPARENT;
    // The main button, in the two colors of the icon.
    let [deep, bright] = icon();
    (kit.c.bg_contrast, kit.c.text_contrast) = if dark {
        (bright, color("#0c2229"))
    } else {
        (deep, Color::WHITE)
    };
    // A notice is told by its icon and its title, so its box can stay quiet.
    for tone in [&mut kit.c.warning, &mut kit.c.danger, &mut kit.c.success] {
        (tone.bg, tone.border) = (kit.c.layer_01, kit.c.border_base);
    }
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
