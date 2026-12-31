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

/// The accent of the appearance that the system prefers.
pub fn accent(dark: bool) -> &'static Accent {
    if dark { &DARK } else { &LIGHT }
}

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
    let accent = accent(dark);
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
paper {{ color: transparent; }}
paper > image {{ color: rgb(0 0 0 / 45%); -gtk-icon-size: 28px; }}
paper > .number {{ background: var(--accent-bg-color); color: var(--accent-fg-color);
  border-radius: 99px; min-width: 12px; min-height: 20px; padding: 1px 5px; font-size: smaller; font-weight: 700;
  font-feature-settings: \"tnum\"; }}
paper > .warning, paper > .signature {{ -gtk-icon-size: 14px; padding: 5px; border-radius: 99px; }}
paper > .warning {{ background: var(--warning-bg-color); color: var(--warning-fg-color); }}
paper > .signature {{ background: var(--accent-bg-color); color: var(--accent-fg-color); }}
paper > .remove {{ min-width: 24px; min-height: 24px; padding: 0; -gtk-icon-size: 12px; }}
.mark {{ background: var(--accent-color); border-radius: 99px; }}
.pages {{ background: none; padding: 12px 10px 12px 0; }}
.pages > child {{ padding: 0; margin: 0; background: none; outline: none; box-shadow: none; }}
.pages:not(.splitting) > child:selected paper {{ color: var(--accent-color); }}
.pages:not(.splitting) > child:selected .pill {{ background: var(--accent-bg-color); color: var(--accent-fg-color); }}
.pages .page-cell {{ padding: 8px 0 6px 0; }}
.pages .body {{ border-radius: 9px; outline: 0 solid transparent; outline-offset: 6px; }}
.pages > child:focus:focus-visible .body {{ outline: 2px solid color-mix(in srgb, var(--accent-color) 55%, transparent); }}
.pages .pill {{ border-radius: 99px; margin-top: 7px; min-width: 14px; padding: 1px 8px; font-weight: 600;
  font-feature-settings: \"tnum\"; }}
.pages .dot {{ min-width: 7px; min-height: 7px; border-radius: 99px; }}
.pages .tint-0 {{ background: var(--accent-teal); }}
.pages .tint-1 {{ background: var(--accent-orange); }}
.pages .tint-2 {{ background: var(--accent-purple); }}
.pages .tint-3 {{ background: var(--accent-pink); }}
.pages .tint-4 {{ background: var(--accent-slate); }}
.pages .tint-5 {{ background: var(--accent-yellow); }}
.pages .lifted .body {{ opacity: 0.35; }}
.pages .left-out paper {{ opacity: 0.4; }}
.pages .cut {{ background: none; box-shadow: none; padding: 0; margin: 0; min-width: 0; min-height: 0; opacity: 0;
  border-radius: 0; color: color-mix(in srgb, currentColor 65%, transparent); }}
.pages > child:hover .cut, .pages > child:focus-visible .cut, .pages .cut.made {{ opacity: 1; filter: none; }}
.pages .cut .line {{ border-left: 2px dashed currentColor; }}
.pages .cut image {{ -gtk-icon-size: 12px; min-width: 20px; min-height: 20px; border-radius: 99px;
  background: var(--window-bg-color); box-shadow: 0 0 0 1px color-mix(in srgb, currentColor 40%, transparent); }}
.pages .cut:hover, .pages .cut.made {{ color: var(--accent-color); }}
.pages .cut.made image {{ background: var(--accent-bg-color); color: var(--accent-fg-color); box-shadow: none; }}
canvas {{ background: var(--sidebar-bg-color); }}
/* It would tint the first line of what is seen of a page. */
.editor-pages undershoot {{ background: none; box-shadow: none; }}
/* Behind the pages of the editor only its ends would be seen: there it is around the pages. */
.desk.open.editing {{ background: none; box-shadow: none; }}
.desk.open .drop-frame {{ background: color-mix(in srgb, var(--accent-bg-color) 9%, transparent);
  box-shadow: inset 0 0 0 2px var(--accent-color); }}
/* Beside the longest names of the panel, such as Dimensione. */
button.pill.narrow {{ padding-left: 12px; padding-right: 12px; }}
spinbutton.narrow > button {{ min-width: 26px; padding-left: 0; padding-right: 0; }}
.editor-bar {{ padding: 6px 12px; border-bottom: 1px solid var(--border-color); }}
.editor-bar menubutton.chosen > button {{ background: color-mix(in srgb, currentColor 10%, transparent); }}
.editor-foot {{ padding: 3px 6px; }}
.editor-foot button {{ min-height: 24px; padding: 3px 8px; font-weight: 500; }}
.editor-foot entry {{ min-height: 24px; }}
.thumbs {{ background: none; padding: 6px 0; }}
.thumbs > row {{ padding: 0; margin: 0 8px; border-radius: 9px; background: none; }}
.thumbs > row:hover {{ background: color-mix(in srgb, currentColor 5%, transparent); }}
.thumbs > row:selected {{ background: color-mix(in srgb, var(--accent-bg-color) 16%, transparent); }}
.thumbs .thumb {{ padding: 10px 0 8px 0; }}
.thumbs .pill {{ border-radius: 99px; margin-top: 7px; min-width: 14px; padding: 1px 8px; font-weight: 600;
  font-feature-settings: \"tnum\"; }}
.thumbs > row:selected .pill {{ background: var(--accent-bg-color); color: var(--accent-fg-color); }}
.fallen {{ color: rgb(0 0 0 / 75%); }}
.fallen button {{ color: rgb(0 0 0 / 85%); background: rgb(0 0 0 / 10%); }}
.warning-below {{ padding: 6px 10px; border-radius: 9px; font-size: smaller; }}
.strip {{ padding: 10px 12px 10px 16px; border-bottom: 1px solid var(--border-color); }}
.strip .message {{ font-size: smaller; }}
.swatch {{ padding: 4px; min-width: 22px; min-height: 22px; }}
.swatch:checked {{ background: none; box-shadow: inset 0 0 0 2px var(--accent-color); }}
.usual > button {{ min-width: 24px; padding: 4px; }}
.actions button {{ padding: 5px 7px; font-weight: 500; }}
.no-pages {{ padding: 8px 14px; border-radius: 9px; }}
.no-pages:focus-visible {{ outline: 2px solid color-mix(in srgb, var(--accent-color) 55%, transparent); }}
.pages-bar {{ padding: 4px 14px 4px 18px; min-height: 30px; }}
.pages-bar .remove {{ min-width: 24px; min-height: 24px; padding: 0; margin-left: 4px; -gtk-icon-size: 12px; }}
.pages-bar scale {{ padding: 4px 8px; }}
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
