//! Colours, type and egui style.

use egui::*;

use crate::model::Category;
use crate::win;

pub const WINDOW: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x21);
pub const SIDEBAR: Color32 = Color32::from_rgb(0x28, 0x28, 0x2b);
pub const GROUP: Color32 = Color32::from_rgb(0x29, 0x29, 0x2c);
pub const CONTROL: Color32 = Color32::from_rgb(0x3b, 0x3b, 0x3f);
pub const CONTROL_HOVER: Color32 = Color32::from_rgb(0x48, 0x48, 0x4d);
pub const RAISED: Color32 = Color32::from_rgb(0x5a, 0x5a, 0x60);
pub const LINE: Color32 = Color32::from_rgb(0x37, 0x37, 0x3b);
pub const INK: Color32 = Color32::from_rgb(0xec, 0xec, 0xee);
pub const INK_2: Color32 = Color32::from_rgb(0xa6, 0xa6, 0xad);
pub const INK_3: Color32 = Color32::from_rgb(0x7c, 0x7c, 0x84);
/// The logo's sun, and the only accent in the interface.
pub const SUN: Color32 = Color32::from_rgb(0xff, 0xab, 0x4d);
pub const ON_SUN: Color32 = Color32::from_rgb(0x2b, 0x1a, 0x05);
pub const DANGER: Color32 = Color32::from_rgb(0xff, 0x6b, 0x62);

/// The first five are checked for colour blindness in this stacking order against `GROUP`.
pub fn category(category: Category) -> Color32 {
    match category {
        Category::Productive => Color32::from_rgb(0x33, 0x8c, 0xed),
        Category::Communication => Color32::from_rgb(0x00, 0xa8, 0x88),
        Category::Entertainment => Color32::from_rgb(0x98, 0x87, 0xef),
        Category::Social => Color32::from_rgb(0xe2, 0x4d, 0x8b),
        Category::Games => Color32::from_rgb(0x0a, 0xac, 0x23),
        Category::Utilities => Color32::from_rgb(0xa6, 0xa6, 0xad),
        Category::Other => Color32::from_rgb(0x74, 0x74, 0x7b),
    }
}

/// The colour an app is known by: the strongest one in its logo, made light or dark enough to see on `GROUP`.
/// `None` for logos in black, white and grey.
pub fn of_logo(logo: &ColorImage) -> Option<Color32> {
    const HUES: usize = 36;
    // For each hue its strength, and red, green and blue weighted by that.
    let mut hues = [[0.0f32; 4]; HUES];
    for [r, g, b, _] in logo.pixels().iter().filter(|p| p.a() > 200).map(Color32::to_array) {
        let strength = f32::from(r.max(g).max(b) - r.min(g).min(b));
        if strength >= 40.0 {
            let hue = (ecolor::Hsva::from_srgb([r, g, b]).h * HUES as f32) as usize % HUES;
            for (sum, value) in hues[hue].iter_mut().zip([1.0, r.into(), g.into(), b.into()]) {
                *sum += strength * value;
            }
        }
    }
    // Together with its neighbours, so that a shade between two hues is not split.
    let around = |i: usize| -> [f32; 4] {
        std::array::from_fn(|v| hues[(i + HUES - 1) % HUES][v] + hues[i][v] + hues[(i + 1) % HUES][v])
    };
    let [strength, r, g, b] = (0..HUES).map(around).max_by(|a, b| a[0].total_cmp(&b[0]))?;
    if strength < logo.pixels().len() as f32 * 4.0 {
        return None;
    }
    let mut color = Color32::from_rgb((r / strength) as u8, (g / strength) as u8, (b / strength) as u8);
    for _ in 0..12 {
        color = match Rgba::from(color).intensity() {
            dark if dark < 0.2 => color.lerp_to_gamma(Color32::WHITE, 0.08),
            bright if bright > 0.6 => color.lerp_to_gamma(Color32::BLACK, 0.06),
            _ => break,
        };
    }
    Some(color)
}

/// Changes the shade of each colour that looks too much like one before it.
pub fn tell_apart(colors: &mut [Color32]) {
    let distance = |a: Color32, b: Color32| {
        let apart = |i: usize| f32::from(a.to_array()[i]) - f32::from(b.to_array()[i]);
        (apart(0).powi(2) + apart(1).powi(2) + apart(2).powi(2)).sqrt()
    };
    for i in 1..colors.len() {
        // The colour itself, then lighter and darker ones in order of preference.
        let shades = [0.0, 0.35, -0.3, 0.6, 0.17, -0.15, 0.8].map(|by: f32| {
            let toward = if by < 0.0 { Color32::BLACK } else { Color32::WHITE };
            let shade = colors[i].lerp_to_gamma(toward, by.abs());
            (shade, colors[..i].iter().map(|before| distance(*before, shade)).fold(f32::MAX, f32::min))
        });
        let furthest = shades.into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
        colors[i] = shades.into_iter().find(|s| s.1 >= 60.0).or(furthest).map_or(colors[i], |s| s.0);
    }
}

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}

pub fn install(ctx: &Context) {
    install_fonts(ctx);
    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, body(11.5)),
            (TextStyle::Body, body(13.0)),
            (TextStyle::Button, body(13.0)),
            (TextStyle::Heading, strong(15.0)),
            (TextStyle::Monospace, body(13.0)),
        ]
        .into();
        style.animation_time = if win::animations_are_on() { 0.16 } else { 0.0 };
        style.interaction.selectable_labels = false;
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(10.0, 4.0);
        style.spacing.interact_size = vec2(36.0, 26.0);
        style.spacing.menu_margin = Margin::same(5);
        style.spacing.combo_height = 260.0;
        style.spacing.scroll = style::ScrollStyle {
            bar_width: 8.0,
            floating_width: 4.0,
            foreground_color: false,
            ..style::ScrollStyle::floating()
        };

        let v = &mut style.visuals;
        v.panel_fill = WINDOW;
        v.window_fill = Color32::from_rgb(0x2e, 0x2e, 0x32);
        v.window_stroke = Stroke::new(1.0, Color32::from_rgb(0x4a, 0x4a, 0x4f));
        v.window_corner_radius = 12.into();
        v.menu_corner_radius = 8.into();
        v.popup_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(110) };
        v.window_shadow = Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(140) };
        v.extreme_bg_color = Color32::from_rgb(0x1a, 0x1a, 0x1c);
        v.override_text_color = Some(INK);
        v.weak_text_color = Some(INK_2);
        v.selection.bg_fill = SUN.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, INK);
        v.interact_cursor = None;
        for (state, fill) in [
            (&mut v.widgets.inactive, CONTROL),
            (&mut v.widgets.hovered, CONTROL_HOVER),
            (&mut v.widgets.active, CONTROL_HOVER),
            (&mut v.widgets.open, CONTROL_HOVER),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke = Stroke::new(1.0, INK);
            state.corner_radius = 6.into();
            state.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, INK);
    });
}

pub fn has_motion(ui: &Ui) -> bool {
    ui.style().animation_time > 0.0
}

/// Follows `target` quickly at first and then settles, wherever it was when the target changed.
pub fn glide(ui: &Ui, id: impl std::hash::Hash + std::fmt::Debug, target: f32) -> f32 {
    let id = Id::unique(("glide", id));
    let ctx = ui.ctx();
    let from = ctx.data(|d| d.get_temp(id)).unwrap_or(target);
    let step = if has_motion(ui) { 1.0 - (-18.0 * ui.input(|i| i.stable_dt).min(0.05)).exp() } else { 1.0 };
    let mut value = from + (target - from) * step;
    if (target - value).abs() < 0.25 {
        value = target;
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, value));
    value
}

/// 0 to 1 and back, for hovering and switching.
pub fn fade(ui: &Ui, id: Id, on: bool) -> f32 {
    ui.ctx().animate_bool_responsive(id, on)
}

/// Uses the fonts Windows ships: Segoe UI Variable on 11, Segoe UI on 10.
fn install_fonts(ctx: &Context) {
    let folder = std::path::Path::new(&std::env::var_os("WINDIR").unwrap_or_default()).join("Fonts");
    let variable = std::fs::read(folder.join("SegUIVar.ttf"));
    let mut fonts = FontDefinitions::empty();
    for (family, name, weight, optical_size, fallback) in [
        (FontFamily::Proportional, "body", 400.0, 12.0, "segoeui.ttf"),
        (FontFamily::Name("strong".into()), "strong", 600.0, 12.0, "seguisb.ttf"),
        (FontFamily::Name("display".into()), "display", 600.0, 36.0, "seguisb.ttf"),
    ] {
        let mut names = Vec::new();
        let data = match &variable {
            Ok(bytes) => Some(FontData::from_owned(bytes.clone()).tweak(FontTweak {
                coords: epaint::text::VariationCoords::new([(b"wght", weight), (b"opsz", optical_size)]),
                ..FontTweak::default()
            })),
            Err(_) => std::fs::read(folder.join(fallback)).ok().map(FontData::from_owned),
        };
        if let Some(data) = data {
            fonts.font_data.insert(name.into(), data.into());
            names.push(name.to_owned());
        }
        fonts.families.insert(family, names);
    }
    fonts.families.insert(FontFamily::Monospace, vec!["body".into()]);
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logo(colors: &[(Color32, usize)]) -> ColorImage {
        let pixels: Vec<_> = colors.iter().flat_map(|(color, count)| vec![*color; *count]).collect();
        ColorImage::new([pixels.len(), 1], pixels)
    }

    #[test]
    fn apps_get_the_main_colour_of_their_logo() {
        let orange = Color32::from_rgb(0xd9, 0x77, 0x57);
        let background = [(Color32::WHITE, 500), (Color32::TRANSPARENT, 200)];
        let with = |color, count| [background[0], background[1], (color, count), (Color32::from_rgb(0, 160, 70), 40)];
        assert_eq!(of_logo(&logo(&with(orange, 300))), Some(orange));
        // A navy logo would disappear on the dark background, and a pale yellow one would glare.
        let navy = of_logo(&logo(&with(Color32::from_rgb(8, 20, 90), 300))).unwrap();
        assert!(navy.b() > navy.r() + 30 && Rgba::from(navy).intensity() >= 0.19, "{navy:?}");
        assert!(Rgba::from(of_logo(&logo(&with(Color32::YELLOW, 300))).unwrap()).intensity() <= 0.61);
        // Red and yellow side by side, as in Chrome's, do not make orange.
        let [red, yellow] = [Color32::from_rgb(0xea, 0x43, 0x35), Color32::from_rgb(0xfb, 0xbc, 0x05)];
        assert_eq!(of_logo(&logo(&[(red, 100), (yellow, 100)])), Some(yellow));
        assert_eq!(of_logo(&logo(&[(red, 200), (yellow, 100)])), Some(red));
        assert_eq!(of_logo(&logo(&background)), None);
        assert_eq!(of_logo(&logo(&[(Color32::BLACK, 9)])), None);
    }

    #[test]
    fn apps_with_the_same_colour_get_different_shades() {
        let blue = Color32::from_rgb(0x33, 0x8c, 0xed);
        let mut colors = [RAISED, blue, blue, INK_2, blue, INK_2, INK_2, INK_2, INK_2];
        tell_apart(&mut colors);
        assert_eq!((colors[1], colors[3]), (blue, INK_2));
        for i in 0..colors.len() {
            assert!(!colors[..i].contains(&colors[i]), "{colors:?}");
        }
    }
}
