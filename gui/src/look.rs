//! Colors and sizes. Black and white, and one red: filled for the one thing to press, and for the
//! line of a chart, progress and news. What is wrong or deletes something is red too, so it is
//! never only that: it has a sign and words, and its button is an outline. What is chosen,
//! switched on or runs is as the words are. Green is only for lines that were added. Lists are
//! rows on the page with a line between them, not boxes: only what was printed, what is typed and
//! what needs an answer has an edge around it.

use rune::{Color, Shadow, hex};
use rune_kit::{CheckboxColors, Elevation, Kit, PaletteFocus, PaletteSeed, SwitchLook, glyphs};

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

/// The edge of what is typed in, ticked or switched: where it is has to be seen.
fn edge(dark: bool) -> Color {
    color(if dark { "#8a8a8a" } else { "#6b6b6b" })
}

/// The red of the icon, with white words on it.
const RED: &str = "#e5141e";

pub fn kit(dark: bool) -> Kit {
    let seed = if dark {
        PaletteSeed {
            bg: Color::BLACK,
            fg: Color::WHITE,
            // Brighter, as it is thin: words and lines.
            accent: color("#ff4040"),
        }
    } else {
        PaletteSeed {
            bg: Color::WHITE,
            fg: Color::BLACK,
            accent: color("#d90412"),
        }
    };
    // A field with a red ring would look wrong.
    let mut kit = Kit::from_palette_focus(seed, PaletteFocus::Ink);
    // The derived ones are hard to see at small sizes.
    kit.c.text_muted = color(if dark { "#c8c8c8" } else { "#3a3a3a" });
    kit.c.text_faint = color(if dark { "#a3a3a3" } else { "#595959" });
    (kit.c.icon_faint, kit.c.icon_weaker) = (kit.c.text_faint, kit.c.text_faint);
    kit.c.border_disabled = color(if dark { "#5a5a5a" } else { "#a8a8a8" });
    (kit.c.layer_01, kit.c.bg_deep) = if dark {
        (color("#121212"), color("#0d0d0d"))
    } else {
        (color("#f5f5f5"), color("#f5f5f5"))
    };
    // A switch that is off.
    kit.c.layer_04 = color(if dark { "#333333" } else { "#e0e0e0" });
    (kit.c.border_weak, kit.c.border_base) = if dark {
        (color("#2e2e2e"), color("#4a4a4a"))
    } else {
        (color("#dcdcdc"), color("#b8b8b8"))
    };
    // Flat: the derived sheen on buttons looks dirty on white.
    kit.c.depth_top = Color::TRANSPARENT;
    kit.c.depth_bottom = Color::TRANSPARENT;
    // The main button.
    (kit.c.bg_contrast, kit.c.text_contrast) = (color(RED), Color::WHITE);
    // Under the pointer it gets darker, so that its words stay as easy to read.
    kit.c.contrast_hover = Color::BLACK.alpha(0.1);
    kit.c.contrast_pressed = Color::BLACK.alpha(0.2);
    // A notice is told by its icon and its title, and one about a problem by its edge too.
    (kit.c.danger.fg, kit.c.danger.icon) = (seed.accent, seed.accent);
    (kit.c.warning.fg, kit.c.warning.icon) = (seed.fg, seed.fg);
    kit.c.success.icon = seed.fg;
    for tone in [&mut kit.c.warning, &mut kit.c.danger, &mut kit.c.success] {
        (tone.bg, tone.border) = (kit.c.layer_01, kit.c.border_base);
    }
    kit.c.danger.border = seed.accent;
    // What is switched on, ticked or new.
    kit.c.bg_accent = seed.fg;
    (kit.c.knob, kit.c.knob_on) = (edge(dark), seed.bg);
    kit.metrics.checkbox = Some(CheckboxColors {
        fill: seed.fg,
        border: seed.fg,
        mark: seed.bg,
        unchecked_border: Some(edge(dark)),
        ..CheckboxColors::kit(&kit)
    });
    kit.metrics.switch_look = Some(SwitchLook {
        track_border: 1.0,
        track_border_off: edge(dark),
        ..SwitchLook::flat(&kit)
    });
    // A field has an edge of its own, so the edges of menus and dialogs are set here too: while
    // the kit has a `ring`, all take its color.
    kit.ring = None;
    let Elevation {
        floating, overlay, ..
    } = &mut kit.elevation;
    for shadow in floating.iter_mut().chain(overlay) {
        if shadow.blur == 0.0 {
            shadow.color = kit.c.border_base;
        }
    }
    kit.elevation = kit.elevation.with_input(vec![Shadow {
        spread: 1.0,
        color: edge(dark),
        inset: true,
        ..Shadow::default()
    }]);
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
    fn fields_and_switches_can_be_seen_in_both_themes() {
        for dark in [false, true] {
            let c = kit(dark).c;
            for ground in [c.bg_base, c.layer_01, c.bg_deep] {
                let contrast = edge(dark).contrast(ground);
                assert!(contrast >= 3.0, "dark {dark}: {contrast}");
            }
        }
    }

    #[test]
    fn the_red_can_be_seen_in_both_themes_and_read_on_the_main_button() {
        for dark in [false, true] {
            let c = kit(dark).c;
            for over in [c.contrast_hover.a, c.contrast_pressed.a, 0.0] {
                let red = c.bg_contrast.mix(Color::BLACK, over);
                assert!(c.text_contrast.contrast(red) >= 4.5);
            }
            for red in [c.bg_contrast, c.icon_accent, c.danger.icon] {
                for ground in [c.bg_base, c.layer_01] {
                    let contrast = red.contrast(ground);
                    assert!(contrast >= 3.0, "dark {dark}: {contrast}");
                }
            }
        }
    }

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
