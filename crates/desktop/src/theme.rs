//! Shared theme colors and styles for the shell and server lists.
use crate::locale::Msg;
use gpui_kit::{
    App, Div, FontWeight, Hsla, ParentElement, SharedString, Styled,
    assets::IconName,
    component::{
        ActiveTheme, ColorName, Disableable, Icon, Sizable, Theme, ThemeConfig, ThemeMode,
        dialog::{DialogClose, DialogFooter},
        h_flex,
        tag::Tag,
        v_flex,
    },
    div, rems, rgb,
};
use std::rc::Rc;

// Register both configurations so a system appearance change also restores the
// Hub palette, including Kit's derived button, menu and focus states.
pub(crate) fn install(theme: &mut Theme) {
    theme.light_theme = palette(ThemeMode::Light);
    theme.dark_theme = palette(ThemeMode::Dark);
    let current = if theme.is_dark() {
        &theme.dark_theme
    } else {
        &theme.light_theme
    };
    theme.apply_config(&current.clone());
}

fn palette(mode: ThemeMode) -> Rc<ThemeConfig> {
    let pair = |light: &'static str, dark: &'static str| -> Option<SharedString> {
        Some(if mode.is_dark() { dark } else { light }.into())
    };
    let mut config = ThemeConfig::default();
    config.name = if mode.is_dark() {
        "Hub Dark"
    } else {
        "Hub Light"
    }
    .into();
    config.mode = mode;
    // Kit uses this as the rem for controls, virtual rows and panel geometry.
    config.font_size = Some(17.);
    config.radius = Some(8);
    config.radius_lg = Some(12);
    let c = &mut config.colors;
    c.background = pair("#f3f6f8", "#141c23");
    c.foreground = pair("#22343d", "#e0e8ed");
    c.group_box = pair("#ffffff", "#1b252e");
    c.popover = pair("#ffffff", "#202c36");
    c.primary = pair("#187b59", "#67cda4");
    c.primary_foreground = pair("#ffffff", "#11271e");
    c.secondary = pair("#edf1f4", "#2a3641");
    c.secondary_foreground = pair("#42545e", "#c4d0d8");
    c.muted = pair("#f0f4f6", "#222e38");
    c.muted_foreground = pair("#657680", "#93a5b2");
    c.accent = pair("#eaf4ef", "#263e36");
    c.accent_foreground = pair("#166347", "#a5e5c9");
    c.border = pair("#e2e8ec", "#303d48");
    c.input = pair("#dce3e8", "#364550");
    c.ring = c.primary.clone();
    c.danger = pair("#c44848", "#ed8987");
    c.success = c.primary.clone();
    c.warning = pair("#a77718", "#e2b95f");
    c.sidebar = pair("#ffffff", "#182129");
    c.sidebar_foreground = c.muted_foreground.clone();
    c.sidebar_accent = pair("#eaf6f0", "#233c33");
    c.sidebar_accent_foreground = pair("#166347", "#8cdab8");
    c.title_bar = c.sidebar.clone();
    c.button = c.group_box.clone();
    c.button_hover = c.muted.clone();
    c.button_active = c.secondary.clone();
    c.tab_active = c.group_box.clone();
    c.tab_bar_segmented = c.muted.clone();
    c.tab_foreground = c.muted_foreground.clone();
    c.table = c.group_box.clone();
    c.table_head = pair("#f8fafb", "#1e2933");
    c.description_list_label = c.table_head.clone();
    c.table_hover = pair("#187b590a", "#67cda40a");
    c.table_active = pair("#187b5914", "#67cda414");
    c.table_active_border = c.primary.clone();
    c.table_row_border = pair("#e2e8eca6", "#303d48a6");
    c.scrollbar = pair("#00000000", "#00000000");
    c.scrollbar_thumb = pair("#65768066", "#93a5b266");
    c.scrollbar_thumb_hover = c.muted_foreground.clone();
    Rc::new(config)
}

// Geist covers Latin only. Prefer a screen UI face for Chinese on Windows
// before DirectWrite falls back to the rest of the system font collection.
#[cfg(windows)]
pub(crate) fn ui_font(cx: &App) -> gpui_kit::Font {
    static FALLBACK: std::sync::LazyLock<gpui_kit::FontFallbacks> =
        std::sync::LazyLock::new(|| {
            gpui_kit::FontFallbacks::from_fonts(vec!["Microsoft YaHei UI".into()])
        });
    gpui_kit::Font {
        fallbacks: Some(FALLBACK.clone()),
        ..gpui_kit::font(cx.theme().font_family.clone())
    }
}

pub(crate) fn favorite(t: &Theme) -> Hsla {
    rgb(if t.is_dark() { 0xe5be6b } else { 0xb07b20 }).into()
}

// The same mode must carry the same classification color in every view.
pub(crate) fn mode_tag(mode: &str, t: &Theme) -> Tag {
    let color = match mode {
        "versus" => Some(ColorName::Rose),
        "realism" => Some(ColorName::Amber),
        "coop" => Some(ColorName::Emerald),
        "survival" => Some(ColorName::Sky),
        "scavenge" => Some(ColorName::Violet),
        _ => None,
    };
    let tag = if let Some(color) = color {
        let base = color.scale(500);
        Tag::custom(
            base.opacity(if t.is_dark() { 0.15 } else { 0.10 }),
            color.scale(if t.is_dark() { 300 } else { 700 }),
            base.opacity(if color == ColorName::Amber {
                0.35
            } else {
                0.30
            }),
        )
    } else {
        Tag::custom(t.muted, t.muted_foreground, t.border)
    };
    tag.small()
        .py_0()
        .px_2()
        .h(rems(1.25))
        .text_xs()
        .rounded(t.radius * 0.75)
}

pub(crate) fn page() -> Div {
    v_flex().flex_1().min_w_0().min_h_0().h_full().gap_2p5()
}

pub(crate) fn heading(title: &'static str) -> Div {
    h_flex().flex_shrink_0().min_h_8().gap_2p5().child(
        div()
            .truncate()
            .text_lg()
            .font_weight(FontWeight::BOLD)
            .child(title),
    )
}

pub(crate) fn meta(text: String, cx: &App) -> Div {
    let t = cx.theme();
    h_flex()
        .flex_shrink_0()
        .justify_center()
        .h(rems(1.625))
        .px_2()
        .rounded(t.radius)
        .bg(t.group_box)
        .border_1()
        .border_color(t.border)
        .text_color(t.muted_foreground)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

pub(crate) fn panel(cx: &App) -> Div {
    let t = cx.theme();
    v_flex()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .bg(t.group_box)
        .border_1()
        .border_color(t.border)
        .rounded(t.radius_lg)
}

pub(crate) fn section_icon(icon: IconName, cx: &App) -> Div {
    let t = cx.theme();
    h_flex()
        .size(rems(2.875))
        .flex_shrink_0()
        .justify_center()
        .rounded(t.radius_lg)
        .border_1()
        .border_color(t.primary.opacity(0.15))
        .bg(t.sidebar_accent)
        .text_color(t.primary)
        .child(Icon::new(icon).size_5())
}

pub(crate) fn dialog_footer(l: crate::locale::Locale, busy: bool) -> DialogFooter {
    let cancel = l.tr(Msg::Cancel);
    // Kit's DialogClose fills its parent. Give it one button slot so the
    // cancel action doesn't stretch across the whole dialog.
    DialogFooter::new().child(div().w_20().h_8().child(
        DialogClose::new().trigger(|b| b.label(cancel).accessibility_label(cancel).disabled(busy)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hub_palette_reloads_the_action_and_surface_colors_in_both_modes() {
        let mut theme = Theme::default();
        install(&mut theme);
        for (config, primary, panel) in [
            (theme.dark_theme.clone(), 0x67cda4, 0x1b252e),
            (theme.light_theme.clone(), 0x187b59, 0xffffff),
        ] {
            theme.apply_config(&config);
            assert_eq!(theme.font_size, gpui_kit::px(17.));
            assert_eq!(theme.primary, Hsla::from(rgb(primary)));
            assert_eq!(theme.tokens.button_primary.color, theme.primary);
            assert_eq!(theme.tokens.table.color, Hsla::from(rgb(panel)));
            assert_eq!(theme.group_box, Hsla::from(rgb(panel)));
            assert_ne!(theme.group_box, theme.background);
            assert_eq!(theme.title_bar, theme.sidebar);
        }
    }
}
