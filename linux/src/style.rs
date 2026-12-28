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

/// How large the person wants the text, where 1 is normal.
pub fn text_scale() -> f64 {
    // In 1024ths of a point, over the 96 of normal text.
    let dpi = gtk::Settings::default().map_or(0, |settings| settings.gtk_xft_dpi());
    if dpi > 0 {
        f64::from(dpi) / 1024.0 / 96.0
    } else {
        1.0
    }
}

/// The styles of the app for one appearance.
pub fn css(dark: bool) -> String {
    let accent = if dark { &DARK } else { &LIGHT };
    format!(
        ":root {{
  --accent-bg-color: {};
  --accent-fg-color: #ffffff;
  --accent-color: {};
}}
.file .name {{ font-weight: 600; margin-top: 8px; }}
.file .caption {{ margin-top: 1px; }}
.file .unlock {{ margin-top: 6px; padding: 3px 12px; min-height: 0; font-size: smaller; }}
.documents {{ background: none; }}
.documents > child {{ padding: 0; margin: 0; border-radius: 12px; }}
sheet > image {{ color: rgb(0 0 0 / 45%); -gtk-icon-size: 28px; }}
sheet > .number {{ background: var(--accent-bg-color); color: var(--accent-fg-color);
  border-radius: 99px; min-width: 12px; min-height: 20px; padding: 1px 5px; font-size: smaller; font-weight: 700;
  font-feature-settings: \"tnum\"; }}
sheet > .warning, sheet > .signature {{ -gtk-icon-size: 14px; padding: 5px; border-radius: 99px; }}
sheet > .warning {{ background: var(--warning-bg-color); color: var(--warning-fg-color); }}
sheet > .signature {{ background: var(--accent-bg-color); color: var(--accent-fg-color); }}
sheet > .remove {{ min-width: 24px; min-height: 24px; padding: 0; -gtk-icon-size: 12px; }}
.mark {{ background: var(--accent-bg-color); border-radius: 99px; }}
.desk.open {{ background: color-mix(in srgb, var(--accent-bg-color) 9%, transparent);
  box-shadow: inset 0 0 0 2px var(--accent-color); }}
/* The desk says it better than a line around the whole window. */
overlay-split-view:drop(active) {{ box-shadow: none; }}
papers {{ color: var(--accent-bg-color); margin-top: 24px; }}
.invitation statuspage > scrolledwindow > viewport > box {{ margin: 18px 12px 36px 12px; }}
.tools .group {{ margin: 14px 12px 4px 12px; font-size: smaller; font-weight: 700; opacity: 0.6; }}
.page {{ padding: 6px 18px 18px 18px; }}
.footer {{ padding: 6px 18px 18px 18px; }}
.adding {{ padding: 8px 8px 8px 16px; }}
.note {{ padding: 10px 12px; }}
.note .message {{ font-size: smaller; }}
.percent {{ font-size: 32pt; font-weight: 300; }}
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
