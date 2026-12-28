//! The green of the app, over the colours of libadwaita.

/// The accent colour in one of the two appearances.
pub struct Accent {
    /// Behind white text, as in the main button.
    pub background: &'static str,
    /// For text, icons and the focus ring over the background of the window.
    pub text: &'static str,
}

/// The green of the Mac app.
pub const LIGHT: Accent = Accent {
    background: "#1f6f5c",
    text: "#1f6f5c",
};

/// Darker than on the Mac behind white text, lighter in text: both must be readable.
pub const DARK: Accent = Accent {
    background: "#2b7d66",
    text: "#6cc7ad",
};

/// The styles of the app for one appearance.
pub fn css(dark: bool) -> String {
    let accent = if dark { &DARK } else { &LIGHT };
    format!(
        ":root {{
  --accent-bg-color: {};
  --accent-fg-color: #ffffff;
  --accent-color: {};
}}
.desk statuspage image {{ color: var(--accent-color); -gtk-icon-style: symbolic; opacity: 1; }}
.desk:focus-visible {{ outline: 2px solid var(--accent-color); outline-offset: -6px; }}
",
        accent.background, accent.text
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contrast between two colours as WCAG measures it.
    fn contrast(a: &str, b: &str) -> f64 {
        let luminance = |colour: &str| {
            let channel = |from: usize| {
                let value = u8::from_str_radix(&colour[from..from + 2], 16).unwrap();
                let value = f64::from(value) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_on_and_in_the_accent() {
        // The backgrounds of libadwaita: views and windows.
        for (accent, backgrounds) in [
            (&LIGHT, ["#ffffff", "#fafafb"]),
            (&DARK, ["#1d1d20", "#2e2e32"]),
        ] {
            assert!(contrast("#ffffff", accent.background) >= 4.5);
            for background in backgrounds {
                assert!(contrast(accent.text, background) >= 4.5, "{background}");
            }
        }
    }
}
