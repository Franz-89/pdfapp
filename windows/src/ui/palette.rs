//! The colours, in light, dark and high contrast.

use super::Surface;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

pub const fn rgb(hex: u32) -> Color {
    Color {
        red: (hex >> 16) as u8,
        green: (hex >> 8) as u8,
        blue: hex as u8,
    }
}

impl Color {
    /// From 1, the same, to 21, black on white: the ratio of the accessibility guidelines.
    pub fn contrast(self, other: Color) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn luminance(self) -> f32 {
        let linear = |channel: u8| {
            let v = f32::from(channel) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.red) + 0.7152 * linear(self.green) + 0.0722 * linear(self.blue)
    }
}

/// A control in its states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fill {
    pub normal: Color,
    pub hovered: Color,
    pub pressed: Color,
    pub text: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub is_dark: bool,
    /// The colours are those chosen in the settings of Windows, and every edge is drawn.
    pub is_high_contrast: bool,
    pub desk: Color,
    /// Around the large pages of a document: a sheet is seen on it without an edge.
    pub board: Color,
    pub panel: Color,
    pub separator: Color,
    pub text: Color,
    pub secondary: Color,
    pub disabled: Color,
    /// The green of the app, or what stands for it.
    pub accent: Fill,
    /// The green where it is a text or a thin line on the background.
    pub link: Color,
    pub control: Fill,
    /// The edge of buttons and fields: decoration, their fill is enough to see them.
    pub edge: Color,
    /// The edge of what is only an edge: an empty check box, the line under a field.
    pub strong_edge: Color,
    pub field: Color,
    /// A row under the pointer, pressed, chosen.
    pub row: Fill,
    pub chosen: Fill,
    /// What is disabled and would be filled.
    pub disabled_fill: Color,
    pub focus: Color,
    pub track: Color,
    /// How far something is, along the track.
    pub gauge: Color,
    pub scroll_bar: Color,
    /// Something of a grid under the pointer. When it is selected it is as a chosen row.
    pub tile: Fill,
    /// A quiet box for something to know.
    pub note: Color,
    /// Dialogs and passing messages, above the rest.
    pub raised: Color,
    /// What must be corrected.
    pub problem: Color,
    pub warning: Color,
    /// They tell apart the files that pages come from, or go to.
    pub tints: [Color; 6],
}

pub const LIGHT: Palette = Palette {
    is_dark: false,
    is_high_contrast: false,
    desk: rgb(0xF3F3F3),
    board: rgb(0xDEDEDE),
    panel: rgb(0xFCFCFC),
    separator: rgb(0xE2E2E2),
    text: rgb(0x1B1B1B),
    secondary: rgb(0x5D5D5D),
    disabled: rgb(0x9E9E9E),
    accent: Fill {
        normal: rgb(0x1F6F5C),
        hovered: rgb(0x2A7A67),
        pressed: rgb(0x378372),
        text: rgb(0xFFFFFF),
    },
    link: rgb(0x1F6F5C),
    control: Fill {
        normal: rgb(0xFEFEFE),
        hovered: rgb(0xF7F7F7),
        pressed: rgb(0xEFEFEF),
        text: rgb(0x1B1B1B),
    },
    edge: rgb(0xD1D1D1),
    strong_edge: rgb(0x858585),
    field: rgb(0xFFFFFF),
    row: Fill {
        normal: rgb(0xFCFCFC),
        hovered: rgb(0xF0F0F0),
        pressed: rgb(0xE9E9E9),
        text: rgb(0x1B1B1B),
    },
    chosen: Fill {
        normal: rgb(0xE3EEEB),
        hovered: rgb(0xDAE8E4),
        pressed: rgb(0xD2E2DE),
        text: rgb(0x1B1B1B),
    },
    disabled_fill: rgb(0xEFEFEF),
    focus: rgb(0x1B1B1B),
    track: rgb(0xD6D6D6),
    gauge: rgb(0x1F6F5C),
    scroll_bar: rgb(0x858585),
    tile: Fill {
        normal: rgb(0xF3F3F3),
        hovered: rgb(0xEAEAEA),
        pressed: rgb(0xE4E4E4),
        text: rgb(0x1B1B1B),
    },
    note: rgb(0xF3F3F3),
    raised: rgb(0xFFFFFF),
    problem: rgb(0xB3261E),
    warning: rgb(0x9D5D00),
    tints: [
        rgb(0x1A7F91),
        rgb(0xC64600),
        rgb(0x8A3FA6),
        rgb(0xC2417F),
        rgb(0x5E7081),
        rgb(0x946800),
    ],
};

pub const DARK: Palette = Palette {
    is_dark: true,
    is_high_contrast: false,
    desk: rgb(0x202020),
    board: rgb(0x181818),
    panel: rgb(0x2B2B2B),
    separator: rgb(0x1A1A1A),
    text: rgb(0xFFFFFF),
    secondary: rgb(0xC5C5C5),
    disabled: rgb(0x787878),
    // White on this green is hard to read: as in the rest of Windows, the text on the accent is
    // black in the dark theme.
    accent: Fill {
        normal: rgb(0x359279),
        hovered: rgb(0x3E9C83),
        pressed: rgb(0x2F8770),
        text: rgb(0x000000),
    },
    link: rgb(0x5FC2A7),
    control: Fill {
        normal: rgb(0x373737),
        hovered: rgb(0x3E3E3E),
        pressed: rgb(0x313131),
        text: rgb(0xFFFFFF),
    },
    edge: rgb(0x4A4A4A),
    strong_edge: rgb(0x9E9E9E),
    field: rgb(0x383838),
    row: Fill {
        normal: rgb(0x2B2B2B),
        hovered: rgb(0x383838),
        pressed: rgb(0x333333),
        text: rgb(0xFFFFFF),
    },
    chosen: Fill {
        normal: rgb(0x2B443D),
        hovered: rgb(0x304D45),
        pressed: rgb(0x283E38),
        text: rgb(0xFFFFFF),
    },
    disabled_fill: rgb(0x343434),
    focus: rgb(0xFFFFFF),
    track: rgb(0x555555),
    gauge: rgb(0x5FC2A7),
    scroll_bar: rgb(0x9E9E9E),
    tile: Fill {
        normal: rgb(0x202020),
        hovered: rgb(0x2D2D2D),
        pressed: rgb(0x292929),
        text: rgb(0xFFFFFF),
    },
    note: rgb(0x343434),
    raised: rgb(0x2C2C2C),
    problem: rgb(0xFF99A4),
    warning: rgb(0xFCE100),
    tints: [
        rgb(0x4CC2D6),
        rgb(0xFF8A4C),
        rgb(0xC88AE0),
        rgb(0xF08DB8),
        rgb(0x9DB0C2),
        rgb(0xE5B93C),
    ],
};

/// The colours of a high contrast theme of Windows.
#[derive(Clone, Copy, Debug)]
pub struct SystemColors {
    pub window: Color,
    pub window_text: Color,
    pub button: Color,
    pub button_text: Color,
    pub highlight: Color,
    pub highlight_text: Color,
    pub disabled_text: Color,
    pub link: Color,
}

impl Palette {
    /// Only the colours of the person's theme, in the pairs they were chosen for.
    pub fn high_contrast(system: SystemColors) -> Palette {
        let chosen = Fill {
            normal: system.highlight,
            hovered: system.highlight,
            pressed: system.highlight,
            text: system.highlight_text,
        };
        let plain = |normal, text| Fill {
            normal,
            hovered: normal,
            pressed: normal,
            text,
        };
        Palette {
            is_dark: system.window.luminance() < 0.2,
            is_high_contrast: true,
            desk: system.window,
            board: system.window,
            panel: system.window,
            separator: system.window_text,
            text: system.window_text,
            secondary: system.window_text,
            disabled: system.disabled_text,
            accent: chosen,
            link: system.link,
            control: plain(system.button, system.button_text),
            edge: system.button_text,
            strong_edge: system.button_text,
            field: system.window,
            row: plain(system.window, system.window_text),
            chosen,
            disabled_fill: system.window,
            focus: system.window_text,
            track: system.window_text,
            gauge: system.highlight,
            scroll_bar: system.window_text,
            tile: plain(system.window, system.window_text),
            note: system.window,
            raised: system.window,
            problem: system.window_text,
            warning: system.window_text,
            tints: [system.window_text; 6],
        }
    }

    pub fn surface(&self, surface: Surface) -> Color {
        match surface {
            Surface::Desk => self.desk,
            Surface::Panel => self.panel,
            Surface::Separator => self.separator,
            Surface::Note => self.note,
            Surface::Toast | Surface::Dialog => self.raised,
            Surface::DropFrame => self.link,
            Surface::Shade => rgb(0x000000),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ratio_of_the_guidelines() {
        let ratio = rgb(0x000000).contrast(rgb(0xFFFFFF));
        assert!((ratio - 21.0).abs() < 0.01);
        assert!((rgb(0x777777).contrast(rgb(0xFFFFFF)) - 4.48).abs() < 0.01);
    }

    const THEMES: [(&str, Palette); 2] = [("light", LIGHT), ("dark", DARK)];

    fn check(theme: &str, least: f32, pairs: &[(&str, Color, &str, Color)]) {
        for (what, ink, on, background) in pairs {
            let ratio = ink.contrast(*background);
            assert!(
                ratio >= least,
                "{theme}: {what} {ink:?} on {on} {background:?} is {ratio:.2}, not {least}"
            );
        }
    }

    /// A colour through which another one is seen, as it is drawn under what the pointer is on.
    fn over(top: Color, opacity: f32, under: Color) -> Color {
        let mix = |top: u8, under: u8| {
            (f32::from(top) * opacity + f32::from(under) * (1.0 - opacity)).round() as u8
        };
        Color {
            red: mix(top.red, under.red),
            green: mix(top.green, under.green),
            blue: mix(top.blue, under.blue),
        }
    }

    fn surfaces(p: &Palette) -> [(&'static str, Color); 4] {
        [
            ("the desk", p.desk),
            ("the panel", p.panel),
            ("a note", p.note),
            ("a dialog", p.raised),
        ]
    }

    fn states(fill: Fill) -> [(&'static str, Color); 3] {
        [
            ("it", fill.normal),
            ("it under the pointer", fill.hovered),
            ("it pressed", fill.pressed),
        ]
    }

    /// The guidelines ask for 4.5 for every text of these sizes, bold ones too.
    #[test]
    fn every_text_can_be_read() {
        for (theme, p) in THEMES {
            let mut pairs = Vec::new();
            for (on, background) in surfaces(&p) {
                pairs.extend([
                    ("a text", p.text, on, background),
                    ("a quiet text", p.secondary, on, background),
                    ("a link", p.link, on, background),
                    ("a problem", p.problem, on, background),
                ]);
                // What is under the pointer without an edge, such as a link or a symbol.
                let lit = over(p.text, 0.06, background);
                pairs.extend([
                    ("a text", p.text, "a quiet button", lit),
                    ("a link", p.link, "a quiet button", lit),
                ]);
            }
            // The words under a sheet, and the hint of an empty field.
            for fill in [p.tile, p.chosen] {
                let quiet = |(on, background)| ("a quiet text", p.secondary, on, background);
                pairs.extend(states(fill).map(quiet));
            }
            pairs.extend([
                ("a text", p.text, "a field", p.field),
                ("a hint", p.secondary, "a field", p.field),
            ]);
            for (what, fill) in [
                ("the main button", p.accent),
                ("a button", p.control),
                ("a row", p.row),
                ("a chosen row", p.chosen),
                ("a tile", p.tile),
            ] {
                pairs.extend(states(fill).map(|(on, back)| (what, fill.text, on, back)));
            }
            check(theme, 4.5, &pairs);
        }
    }

    /// The guidelines ask for 3 for the shapes that are needed to understand or to use something.
    #[test]
    fn every_mark_can_be_seen() {
        for (theme, p) in THEMES {
            let mut pairs = Vec::new();
            for (on, background) in surfaces(&p) {
                pairs.extend([
                    ("the sign of a warning", p.warning, on, background),
                    ("the sign of a problem", p.problem, on, background),
                    ("the main button", p.accent.normal, on, background),
                    ("the edge of a box", p.strong_edge, on, background),
                    ("the ring of the keyboard", p.focus, on, background),
                    ("a scroll bar", p.scroll_bar, on, background),
                    ("a symbol, or what is chosen", p.link, on, background),
                    ("how far a job is", p.gauge, on, background),
                ]);
            }
            pairs.extend([
                ("how far a job is", p.gauge, "its track", p.track),
                ("the line under a field", p.strong_edge, "it", p.field),
                ("the line of the field in use", p.link, "it", p.field),
                (
                    "the inside of a slider",
                    p.accent.normal,
                    "its thumb",
                    p.control.normal,
                ),
                (
                    "the edge of its thumb",
                    p.strong_edge,
                    "it",
                    p.control.normal,
                ),
            ]);
            // The boxes under the pointer.
            for (on, background) in states(p.control) {
                pairs.push(("the edge of a box", p.strong_edge, on, background));
            }
            for (on, background) in states(p.row) {
                pairs.push(("the symbol of a row", p.link, on, background));
                pairs.push(("the ring of the keyboard", p.focus, on, background));
            }
            for fill in [p.tile, p.chosen] {
                for (on, background) in states(fill) {
                    pairs.push(("the edge of what is chosen", p.link, on, background));
                    pairs.push(("the ring of the keyboard", p.focus, on, background));
                    let tint = |color| ("the colour of a file", color, on, background);
                    pairs.extend(p.tints.map(tint));
                }
            }
            check(theme, 3.0, &pairs);
        }
    }

    /// The four themes that come with Windows 11, with the colours it gives to the programs.
    #[test]
    fn the_contrast_themes_of_windows_are_used_in_the_pairs_they_were_made_for() {
        let theme = |colors: [u32; 8]| {
            let [
                window,
                window_text,
                button,
                button_text,
                highlight,
                highlight_text,
                disabled_text,
                link,
            ] = colors.map(rgb);
            Palette::high_contrast(SystemColors {
                window,
                window_text,
                button,
                button_text,
                highlight,
                highlight_text,
                disabled_text,
                link,
            })
        };
        let themes = [
            (
                "Aquatic",
                [
                    0x202020, 0xFFFFFF, 0x202020, 0xFFFFFF, 0x8EE3F0, 0x263B50, 0xA6A6A6, 0x75E9FC,
                ],
            ),
            (
                "Desert",
                [
                    0xFFFAEF, 0x3D3D3D, 0xFFFAEF, 0x202020, 0x903909, 0xFFF5E3, 0x676767, 0x1C5E75,
                ],
            ),
            (
                "Dusk",
                [
                    0x2D3236, 0xFFFFFF, 0x2D3236, 0xB6F6F0, 0xA1BFDE, 0x212D3B, 0xA6A6A6, 0x70EBDE,
                ],
            ),
            (
                "Night sky",
                [
                    0x000000, 0xFFFFFF, 0x000000, 0xFFEE32, 0xD6B4FD, 0x2B2B2B, 0xA6A6A6, 0x8080FF,
                ],
            ),
        ];
        for (name, colors) in themes {
            let p = theme(colors);
            let mut pairs = Vec::new();
            for (on, background) in surfaces(&p) {
                pairs.extend([
                    ("a text", p.text, on, background),
                    ("a link", p.link, on, background),
                    ("a problem", p.problem, on, background),
                    ("the ring of the keyboard", p.focus, on, background),
                ]);
            }
            for (what, fill) in [("a button", p.control), ("what is chosen", p.chosen)] {
                pairs.extend(states(fill).map(|(on, back)| (what, fill.text, on, back)));
            }
            check(name, 4.5, &pairs);
            let edges = [
                ("the edge of a button", p.edge, "the panel", p.panel),
                (
                    "the edge of a button under the pointer",
                    p.accent.normal,
                    "it",
                    p.control.normal,
                ),
                ("how far a job is", p.gauge, "the panel", p.panel),
            ];
            check(name, 3.0, &edges);
        }
    }

    #[test]
    fn high_contrast_has_no_colour_of_ours() {
        let system = SystemColors {
            window: rgb(0x000001),
            window_text: rgb(0x000002),
            button: rgb(0x000003),
            button_text: rgb(0x000004),
            highlight: rgb(0x000005),
            highlight_text: rgb(0x000006),
            disabled_text: rgb(0x000007),
            link: rgb(0x000008),
        };
        let p = Palette::high_contrast(system);
        assert!(p.is_dark && p.is_high_contrast);
        for color in [
            p.desk,
            p.panel,
            p.separator,
            p.text,
            p.secondary,
            p.disabled,
            p.link,
            p.edge,
            p.strong_edge,
            p.field,
            p.disabled_fill,
            p.focus,
            p.track,
            p.scroll_bar,
        ] {
            assert!(color.red == 0 && color.green == 0 && color.blue <= 8);
        }
        assert_eq!((p.accent.normal, p.accent.text), (rgb(5), rgb(6)));
    }
}
