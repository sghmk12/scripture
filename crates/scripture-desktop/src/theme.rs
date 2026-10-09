//! Look and feel: kind colours (WCAG AA on both themes), severity colours, text
//! styles and the optional CJK fallback font.

use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, Visuals,
};
use scripture_core::Severity;

/// Panel background of the light theme.
pub const LIGHT_PANEL: Color32 = Color32::from_rgb(0xF7, 0xF7, 0xF8);
/// Content (central) background of the light theme.
pub const LIGHT_CONTENT: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// Panel background of the dark theme.
pub const DARK_PANEL: Color32 = Color32::from_rgb(0x1E, 0x1F, 0x22);
/// Content (central) background of the dark theme.
pub const DARK_CONTENT: Color32 = Color32::from_rgb(0x17, 0x18, 0x1A);

/// Maximum width of the Docs content column.
pub const CONTENT_MAX_WIDTH: f32 = 820.0;

/// `(light, dark)` foreground colours for a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KindColor {
    pub light: Color32,
    pub dark: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Built-in and project kinds with fixed colours; other kinds hash into the palette.
const KNOWN: &[(&str, u32, u32)] = &[
    ("system", 0x8250DF, 0xC297FF),
    ("module", 0x0969DA, 0x58A6FF),
    ("class", 0x1A7F37, 0x3FB950),
    ("interface", 0xBF3989, 0xF778BA),
    ("service", 0xBC4C00, 0xFFA657),
    ("utility", 0x57606A, 0xA5AFBA),
    ("data", 0x0E7490, 0x39C5CF),
    ("api", 0x8A6100, 0xE3B341),
    ("event", 0xCF222E, 0xFF7B72),
    ("contract", 0x6639BA, 0xB392F0),
    ("command", 0x2F5BD0, 0x79C0FF),
];

const PALETTE: &[(u32, u32)] = &[
    (0x0969DA, 0x58A6FF),
    (0x1A7F37, 0x3FB950),
    (0xBF3989, 0xF778BA),
    (0xBC4C00, 0xFFA657),
    (0x0E7490, 0x39C5CF),
    (0x8250DF, 0xC297FF),
    (0x8A6100, 0xE3B341),
    (0xCF222E, 0xFF7B72),
];

/// FNV-1a, stable across runs and platforms.
pub fn stable_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub fn kind_color(kind: &str) -> KindColor {
    if let Some((_, l, d)) = KNOWN.iter().find(|(k, _, _)| *k == kind) {
        return KindColor {
            light: rgb(*l),
            dark: rgb(*d),
        };
    }
    let (l, d) = PALETTE[(stable_hash(kind) % PALETTE.len() as u64) as usize];
    KindColor {
        light: rgb(l),
        dark: rgb(d),
    }
}

/// The kind colour for the current theme.
pub fn kind_fg(ui: &egui::Ui, kind: &str) -> Color32 {
    let c = kind_color(kind);
    if ui.visuals().dark_mode {
        c.dark
    } else {
        c.light
    }
}

/// One- or two-letter badge text for a kind (`S`, `M`, `C`, `I`, …).
pub fn kind_letter(kind: &str) -> String {
    match kind {
        "interface" => "I".into(),
        "api" => "A".into(),
        "contract" => "Ct".into(),
        "command" => "Cm".into(),
        "class" => "C".into(),
        "service" => "Sv".into(),
        "system" => "S".into(),
        _ => kind
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_else(|| "?".into()),
    }
}

pub fn error_color(dark: bool) -> Color32 {
    if dark { rgb(0xFF7B72) } else { rgb(0xCF222E) }
}

pub fn warning_color(dark: bool) -> Color32 {
    if dark { rgb(0xE3B341) } else { rgb(0x9A6700) }
}

pub fn info_color(dark: bool) -> Color32 {
    if dark { rgb(0x58A6FF) } else { rgb(0x0969DA) }
}

pub fn added_color(dark: bool) -> Color32 {
    if dark { rgb(0x3FB950) } else { rgb(0x1A7F37) }
}

pub fn severity_color(sev: Severity, dark: bool) -> Color32 {
    match sev {
        Severity::Error => error_color(dark),
        Severity::Warning => warning_color(dark),
        Severity::Info => info_color(dark),
    }
}

/// Background tint for diff lines.
pub fn diff_bg(added: bool, dark: bool) -> Color32 {
    match (added, dark) {
        (true, false) => Color32::from_rgb(0xE6, 0xFF, 0xEC),
        (false, false) => Color32::from_rgb(0xFF, 0xEB, 0xE9),
        (true, true) => Color32::from_rgb(0x12, 0x30, 0x1C),
        (false, true) => Color32::from_rgb(0x3A, 0x17, 0x17),
    }
}

/// Relative luminance (WCAG 2.x).
pub fn luminance(c: Color32) -> f64 {
    fn chan(v: u8) -> f64 {
        let s = f64::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * chan(c.r()) + 0.7152 * chan(c.g()) + 0.0722 * chan(c.b())
}

/// WCAG contrast ratio between two opaque colours.
pub fn contrast(a: Color32, b: Color32) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn style_for(theme: Theme) -> egui::Style {
    let dark = theme == Theme::Dark;
    let mut style = egui::Style {
        visuals: if dark {
            Visuals::dark()
        } else {
            Visuals::light()
        },
        ..Default::default()
    };
    style.text_styles = [
        (
            TextStyle::Small,
            FontId::new(11.5, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(14.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Heading,
            FontId::new(26.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        ),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.interact_size.y = 22.0;
    style.spacing.window_margin = Margin::same(12);
    style.url_in_tooltip = true;
    let v = &mut style.visuals;
    v.panel_fill = if dark { DARK_PANEL } else { LIGHT_PANEL };
    v.window_fill = if dark { DARK_PANEL } else { LIGHT_CONTENT };
    v.extreme_bg_color = if dark { DARK_CONTENT } else { LIGHT_CONTENT };
    v.hyperlink_color = if dark { rgb(0x58A6FF) } else { rgb(0x0969DA) };
    // Body text: brighter than egui's defaults for long-form reading.
    v.widgets.noninteractive.fg_stroke.color = if dark {
        Color32::from_gray(212)
    } else {
        Color32::from_gray(36)
    };
    v.widgets.inactive.fg_stroke.color = if dark {
        Color32::from_gray(220)
    } else {
        Color32::from_gray(30)
    };
    // A blinking cursor repaints continuously; the contract is reactive repaint only.
    v.text_cursor.blink = false;
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    v.widgets.noninteractive.bg_stroke = Stroke::new(
        1.0,
        if dark {
            Color32::from_gray(52)
        } else {
            Color32::from_gray(222)
        },
    );
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
    ] {
        w.corner_radius = CornerRadius::same(5);
    }
    v.selection.bg_fill = if dark {
        Color32::from_rgb(0x1F, 0x3A, 0x5F)
    } else {
        Color32::from_rgb(0xDD, 0xEB, 0xFF)
    };
    v.selection.stroke = Stroke::new(1.0, if dark { rgb(0x9CC8FF) } else { rgb(0x0B4FA8) });
    style
}

/// Installs styles for both themes and follows the system theme.
pub fn install(ctx: &egui::Context) {
    ctx.set_style_of(Theme::Light, style_for(Theme::Light));
    ctx.set_style_of(Theme::Dark, style_for(Theme::Dark));
    ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::System);
}

/// Background of the content (Docs) area.
pub fn content_bg(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        DARK_CONTENT
    } else {
        LIGHT_CONTENT
    }
}

/// A system font loaded lazily, only when workspace text needs glyphs that the
/// bundled egui fonts lack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackFont {
    /// Chinese, Japanese and Korean text.
    Cjk,
    /// Arrows, maths operators, box drawing, geometric shapes, dingbats.
    Symbols,
}

impl FallbackFont {
    pub const ALL: [FallbackFont; 2] = [FallbackFont::Symbols, FallbackFont::Cjk];

    pub fn name(self) -> &'static str {
        match self {
            FallbackFont::Cjk => "cjk-fallback",
            FallbackFont::Symbols => "symbols-fallback",
        }
    }

    /// Whether `c` should come from this font (the bundled fonts don't cover it).
    pub fn covers(self, c: char) -> bool {
        let c = c as u32;
        match self {
            FallbackFont::Cjk => matches!(c,
                0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF),
            FallbackFont::Symbols => matches!(c,
                0x2190..=0x21FF | 0x2200..=0x22FF | 0x2300..=0x23FF | 0x2460..=0x24FF | 0x2500..=0x25FF
                    | 0x2700..=0x27BF | 0x27F0..=0x27FF | 0x2900..=0x297F | 0x2B00..=0x2BFF),
        }
    }

    /// Candidate system font files, in preference order.
    pub fn candidates(self) -> &'static [&'static str] {
        match self {
            FallbackFont::Cjk if cfg!(target_os = "macos") => &[
                "/System/Library/Fonts/PingFang.ttc",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/System/Library/Fonts/STHeiti Light.ttc",
            ],
            FallbackFont::Cjk if cfg!(windows) => &[
                "C:\\Windows\\Fonts\\msyh.ttc",
                "C:\\Windows\\Fonts\\msyh.ttf",
                "C:\\Windows\\Fonts\\simsun.ttc",
            ],
            FallbackFont::Cjk => &[
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
            ],
            FallbackFont::Symbols if cfg!(target_os = "macos") => &[
                "/System/Library/Fonts/Apple Symbols.ttf",
                "/System/Library/Fonts/Menlo.ttc",
            ],
            FallbackFont::Symbols if cfg!(windows) => &[
                "C:\\Windows\\Fonts\\seguisym.ttf",
                "C:\\Windows\\Fonts\\cambria.ttc",
            ],
            FallbackFont::Symbols => &[
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
                "/usr/share/fonts/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
            ],
        }
    }
}

/// Adds a fallback font (lowest priority) to both families.
pub fn add_fallback_font(ctx: &egui::Context, font: FallbackFont, bytes: Vec<u8>) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    ctx.add_font(FontInsert::new(
        font.name(),
        egui::FontData::from_owned(bytes),
        vec![
            InsertFontFamily {
                family: FontFamily::Proportional,
                priority: FontPriority::Lowest,
            },
            InsertFontFamily {
                family: FontFamily::Monospace,
                priority: FontPriority::Lowest,
            },
        ],
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_colours_meet_wcag_aa_on_both_themes() {
        let kinds: Vec<&str> = KNOWN
            .iter()
            .map(|(k, _, _)| *k)
            .chain(["custom", "x", "widget"])
            .collect();
        for k in kinds {
            let c = kind_color(k);
            for bg in [LIGHT_PANEL, LIGHT_CONTENT] {
                let r = contrast(c.light, bg);
                assert!(r >= 4.5, "{k} light {r:.2}");
            }
            for bg in [DARK_PANEL, DARK_CONTENT] {
                let r = contrast(c.dark, bg);
                assert!(r >= 4.5, "{k} dark {r:.2}");
            }
        }
        for dark in [false, true] {
            let bgs = if dark {
                [DARK_PANEL, DARK_CONTENT]
            } else {
                [LIGHT_PANEL, LIGHT_CONTENT]
            };
            for c in [
                error_color(dark),
                warning_color(dark),
                info_color(dark),
                added_color(dark),
            ] {
                for bg in bgs {
                    assert!(contrast(c, bg) >= 4.5, "{c:?} on {bg:?}");
                }
            }
        }
    }

    #[test]
    fn unknown_kinds_hash_stably() {
        assert_eq!(kind_color("widget"), kind_color("widget"));
        assert_eq!(stable_hash("abc"), 0xe71fa2190541574b);
    }

    #[test]
    fn fallback_font_ranges() {
        assert!(FallbackFont::Symbols.covers('←'));
        assert!(FallbackFont::Symbols.covers('⟶'));
        assert!(!FallbackFont::Symbols.covers('a'));
        assert!(FallbackFont::Cjk.covers('漢'));
        assert!(FallbackFont::Cjk.covers('か'));
        assert!(!FallbackFont::Cjk.covers('é'));
    }

    #[test]
    fn letters() {
        assert_eq!(kind_letter("module"), "M");
        assert_eq!(kind_letter("interface"), "I");
        assert_eq!(kind_letter("widget"), "W");
        assert_eq!(kind_letter(""), "?");
    }
}
