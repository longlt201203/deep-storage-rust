//! Colours, type and spacing.
//!
//! The identity is geological: a deep, slightly cool ground with one warm
//! accent, like a lamp on a rock face. The accent marks things to act on. Other
//! colour themes change the ground and the accent, never the meaning.
//! Data uses its own fixed, colour-vision-tested palette.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use egui::epaint::text::VariationCoords;
use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak,
    Margin, Shadow, Stroke, TextStyle, Theme, ThemePreference, Vec2, Visuals,
};
use memmap2::Mmap;

use crate::model::category::Category;
use crate::store::settings::{ColorTheme, ThemeChoice};

pub struct Palette {
    pub ground: Color32,
    pub rail: Color32,
    pub card: Color32,
    pub raised: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub good: Color32,
    pub warning: Color32,
    pub critical: Color32,
    /// Neutral fill for folders in the map and unknown data.
    pub folder: Color32,
    pub categories: [Color32; Category::COUNT],
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const DARK: Palette = Palette {
    ground: rgb(0x101417),
    rail: rgb(0x0B0E11),
    card: rgb(0x171C20),
    raised: rgb(0x20272C),
    line: rgb(0x2A3238),
    text: rgb(0xE9EDEF),
    muted: rgb(0xA0ABB2),
    faint: rgb(0x7B878F),
    accent: rgb(0xF0A94B),
    accent_soft: rgb(0x33291B),
    on_accent: rgb(0x1E1405),
    good: rgb(0x0AAC23),
    warning: rgb(0xFBB315),
    critical: rgb(0xF0706F),
    folder: rgb(0x2B343A),
    categories: [
        rgb(0x338CED),
        rgb(0xE76624),
        rgb(0x00A888),
        rgb(0xD28E05),
        rgb(0xE24D8B),
        rgb(0x0AAC23),
        rgb(0x9887EF),
        rgb(0xEB6263),
        rgb(0x6F7C84),
    ],
};

const LIGHT: Palette = Palette {
    ground: rgb(0xF3F4F3),
    rail: rgb(0xE8EBEA),
    card: rgb(0xFFFFFF),
    raised: rgb(0xEEF1F0),
    line: rgb(0xD9DEDD),
    text: rgb(0x182024),
    muted: rgb(0x526068),
    faint: rgb(0x6A777E),
    accent: rgb(0x9A5B08),
    accent_soft: rgb(0xF6E8D2),
    on_accent: rgb(0xFFFFFF),
    good: rgb(0x0A7F1C),
    warning: rgb(0x8F6200),
    critical: rgb(0xC22F30),
    folder: rgb(0xDCE2E1),
    categories: [
        rgb(0x257DE0),
        rgb(0xF47230),
        rgb(0x00B894),
        rgb(0xF2A600),
        rgb(0xEE7FAC),
        rgb(0x008A17),
        rgb(0x6A4CE2),
        rgb(0xEC4647),
        rgb(0x98A3A9),
    ],
};

/// Indexed by [`ColorTheme`], then dark and light. Text, status and data colours
/// are shared, so a file type keeps its colour in every theme.
static PALETTES: [[Palette; 2]; ColorTheme::ALL.len()] = [
    [DARK, LIGHT],
    // Ocean
    [
        Palette {
            ground: rgb(0x0E141B),
            rail: rgb(0x0A0F15),
            card: rgb(0x151D26),
            raised: rgb(0x1D2833),
            line: rgb(0x283542),
            accent: rgb(0x5AB8F0),
            accent_soft: rgb(0x173043),
            on_accent: rgb(0x04141F),
            folder: rgb(0x273542),
            ..DARK
        },
        Palette {
            ground: rgb(0xF1F5F8),
            rail: rgb(0xE5ECF1),
            card: rgb(0xFFFFFF),
            raised: rgb(0xEBF1F5),
            line: rgb(0xD4DEE6),
            accent: rgb(0x0B6299),
            accent_soft: rgb(0xDCEBF7),
            on_accent: rgb(0xFFFFFF),
            folder: rgb(0xD8E2EA),
            ..LIGHT
        },
    ],
    // Forest
    [
        Palette {
            ground: rgb(0x0F1512),
            rail: rgb(0x0A0F0C),
            card: rgb(0x161E19),
            raised: rgb(0x1F2A23),
            line: rgb(0x2A372F),
            accent: rgb(0x6CC98A),
            accent_soft: rgb(0x1B3324),
            on_accent: rgb(0x06170C),
            folder: rgb(0x29372F),
            ..DARK
        },
        Palette {
            ground: rgb(0xF2F5F1),
            rail: rgb(0xE6ECE5),
            card: rgb(0xFFFFFF),
            raised: rgb(0xECF1EB),
            line: rgb(0xD6DFD5),
            accent: rgb(0x1F6B3A),
            accent_soft: rgb(0xDDEEE1),
            on_accent: rgb(0xFFFFFF),
            folder: rgb(0xD9E3D9),
            ..LIGHT
        },
    ],
    // Amethyst
    [
        Palette {
            ground: rgb(0x131218),
            rail: rgb(0x0D0C12),
            card: rgb(0x1B1A22),
            raised: rgb(0x26242F),
            line: rgb(0x33303F),
            accent: rgb(0xB79CF7),
            accent_soft: rgb(0x2D2545),
            on_accent: rgb(0x160B2E),
            folder: rgb(0x322F3D),
            ..DARK
        },
        Palette {
            ground: rgb(0xF5F3F8),
            rail: rgb(0xEBE8F1),
            card: rgb(0xFFFFFF),
            raised: rgb(0xF0EDF5),
            line: rgb(0xDDD8E6),
            accent: rgb(0x6741B5),
            accent_soft: rgb(0xEAE2F8),
            on_accent: rgb(0xFFFFFF),
            folder: rgb(0xE0DCE8),
            ..LIGHT
        },
    ],
];

/// The colour theme in use. Written only by [`install`] and [`apply`].
static CURRENT: AtomicU8 = AtomicU8::new(0);

impl Palette {
    pub fn of(ui: &egui::Ui) -> &'static Self {
        Self::get(usize::from(CURRENT.load(Ordering::Relaxed)), ui.visuals().dark_mode)
    }

    /// The colours of a theme that may not be the one in use.
    pub fn preview(colors: ColorTheme, dark: bool) -> &'static Self {
        Self::get(colors as usize, dark)
    }

    fn get(index: usize, dark: bool) -> &'static Self {
        &PALETTES[index][usize::from(!dark)]
    }

    pub fn category(&self, category: Category) -> Color32 {
        self.categories[category as usize]
    }
}

pub const RADIUS: CornerRadius = CornerRadius::same(8);
pub const SMALL_RADIUS: CornerRadius = CornerRadius::same(5);

const SEMIBOLD: &str = "semibold";

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn install(ctx: &Context, choice: ThemeChoice, colors: ColorTheme) {
    ctx.set_fonts(fonts());
    CURRENT.store(colors as u8, Ordering::Relaxed);
    set_styles(ctx, colors);
    apply(ctx, choice, colors);
}

fn set_styles(ctx: &Context, colors: ColorTheme) {
    for (theme, dark) in [(Theme::Dark, true), (Theme::Light, false)] {
        let palette = Palette::preview(colors, dark);
        ctx.style_mut_of(theme, |style| {
            style.visuals = visuals(theme, palette);
            style.text_styles = [
                (TextStyle::Small, regular(12.0)),
                (TextStyle::Body, regular(14.0)),
                (TextStyle::Button, regular(14.0)),
                (TextStyle::Heading, semibold(24.0)),
                (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
            ]
            .into();
            style.spacing.item_spacing = Vec2::new(8.0, 8.0);
            style.spacing.button_padding = Vec2::new(12.0, 6.0);
            style.spacing.interact_size.y = 30.0;
            style.spacing.menu_margin = Margin::same(6);
            style.spacing.tooltip_width = 420.0;
            style.interaction.selectable_labels = false;
            style.animation_time = 0.12;
        });
    }
}

/// Cheap enough to call every frame: styles are rebuilt only on a change.
pub fn apply(ctx: &Context, choice: ThemeChoice, colors: ColorTheme) {
    if CURRENT.swap(colors as u8, Ordering::Relaxed) != colors as u8 {
        set_styles(ctx, colors);
        ctx.request_repaint();
    }
    ctx.set_theme(match choice {
        ThemeChoice::System => ThemePreference::System,
        ThemeChoice::Dark => ThemePreference::Dark,
        ThemeChoice::Light => ThemePreference::Light,
    });
}

fn visuals(theme: Theme, palette: &Palette) -> Visuals {
    let mut visuals = match theme {
        Theme::Dark => Visuals::dark(),
        Theme::Light => Visuals::light(),
    };
    let shade = if theme == Theme::Dark { 120 } else { 40 };
    visuals.panel_fill = palette.ground;
    visuals.window_fill = palette.card;
    visuals.window_stroke = Stroke::new(1.0, palette.line);
    visuals.window_corner_radius = RADIUS;
    visuals.menu_corner_radius = RADIUS;
    visuals.window_shadow =
        Shadow { offset: [0, 12], blur: 32, spread: 0, color: Color32::from_black_alpha(shade) };
    visuals.popup_shadow =
        Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(shade) };
    visuals.extreme_bg_color = palette.card;
    visuals.faint_bg_color = palette.raised;
    visuals.hyperlink_color = palette.accent;
    visuals.warn_fg_color = palette.warning;
    visuals.error_fg_color = palette.critical;
    visuals.weak_text_color = Some(palette.muted);
    visuals.selection.bg_fill = palette.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0, palette.accent);
    visuals.slider_trailing_fill = true;

    let widgets = &mut visuals.widgets;
    for state in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        state.corner_radius = SMALL_RADIUS;
        state.expansion = 0.0;
        state.fg_stroke = Stroke::new(1.0, palette.text);
        state.bg_fill = palette.raised;
        state.weak_bg_fill = palette.raised;
        state.bg_stroke = Stroke::new(1.0, palette.line);
    }
    widgets.hovered.bg_stroke = Stroke::new(1.0, palette.faint);
    widgets.active.bg_stroke = Stroke::new(1.0, palette.accent);
    visuals
}

/// Uses the fonts Windows already has, so the app looks native and ships no
/// text font. Files are memory-mapped: only the glyph pages in use are read.
/// Scripts these fonts lack come from egui's system font fallback.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let directory = std::env::var_os("WINDIR")
        .map_or_else(|| r"C:\Windows".into(), std::path::PathBuf::from)
        .join("Fonts");
    let load = |file: &str| -> Option<Arc<Mmap>> {
        let file = std::fs::File::open(directory.join(file)).ok()?;
        // SAFETY: installed system fonts are not truncated while in use;
        // Windows denies writes to a mapped file.
        unsafe { Mmap::map(&file) }.ok().map(Arc::new)
    };
    let weighted = |font: Arc<Mmap>, weight: f32| {
        FontData::from_blob(font, 0).tweak(FontTweak {
            coords: VariationCoords::new([(b"wght", weight)]),
            ..FontTweak::default()
        })
    };

    let (body, bold) = if let Some(variable) = load("SegUIVar.ttf") {
        (Some(weighted(variable.clone(), 400.0)), Some(weighted(variable, 600.0)))
    } else {
        // Windows 10.
        let plain = |file| load(file).map(|font| FontData::from_blob(font, 0));
        (plain("segoeui.ttf"), plain("seguisb.ttf"))
    };

    let mut semibold_family =
        fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if let Some(body) = body {
        fonts.font_data.insert("ui".into(), Arc::new(body));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "ui".into());
        semibold_family.insert(0, "ui".into());
    }
    if let Some(bold) = bold {
        fonts.font_data.insert(SEMIBOLD.into(), Arc::new(bold));
        semibold_family.insert(0, SEMIBOLD.into());
    }
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    semibold_family.insert(1_usize.min(semibold_family.len()), "phosphor".into());
    fonts.families.insert(FontFamily::Name(SEMIBOLD.into()), semibold_family);
    fonts
}
