//! Icons on a 16 point grid with a 1.2 point line, as Rune's own.

use rune::Icon;

/// The castle of `assets/icon.svg`, filled.
pub static CASTLE: Icon = Icon {
    name: "dungeon-castle",
    view: 16.0,
    body: r#"<path fill="currentColor" d="M3 3h2v2h2V3h2v2h2V3h2v10h-3V9.5a2 2 0 0 0-4 0V13H3z"/>"#,
};

macro_rules! icons {
    ($($name:ident $id:literal $body:literal;)*) => {$(
        pub static $name: Icon = Icon {
            name: $id,
            view: 16.0,
            body: concat!(
                r#"<g stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none">"#,
                $body,
                "</g>"
            ),
        };
    )*};
}

icons! {
    COMPUTER "dungeon-computer" r#"<rect x="2.5" y="3" width="11" height="7.5" rx="1.5"/><path d="M8 10.5V13M5.5 13H10.5"/>"#;
    UPDATES "dungeon-updates" r#"<path d="M13 8A5 5 0 1 1 11.3 4.2M11.5 2V4.5H9"/>"#;
    SETTINGS "dungeon-settings" r#"<path d="M3 5H8M11.5 5H13M3 11H4.5M8 11H13"/><circle cx="9.75" cy="5" r="1.75"/><circle cx="6.25" cy="11" r="1.75"/>"#;
    MORE "dungeon-more" r#"<path d="M3.75 8H3.76M8 8H8.01M12.25 8H12.26" stroke-width="1.8"/>"#;
    COPIED "dungeon-copied" r#"<path d="M5.5 5.5V3.5A1 1 0 0 1 6.5 2.5H12.5A1 1 0 0 1 13.5 3.5V9.5A1 1 0 0 1 12.5 10.5H10.5"/><rect x="2.5" y="5.5" width="8" height="8" rx="1"/>"#;
}
