//! Clair et sombre : les deux thèmes se chargent, et tout ce qui s'y lit reste lisible.

use easyactions_desktop::{
    config::ThemeChoice,
    screens::{
        elements::ago,
        look::{self, AppAssets},
    },
};
use gpui_kit::{
    App, AssetSource, Hsla, Rgba, TestAppContext, WindowAppearance,
    component::{ActiveTheme, Theme},
};
use jiff::{SignedDuration, Timestamp};

/// Contraste WCAG 2.2 entre deux couleurs opaques, de 1 à 21.
fn contrast(one: Rgba, other: Rgba) -> f32 {
    let luminance = |color: Rgba| {
        let [red, green, blue] = [color.r, color.g, color.b].map(|part| {
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    };
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// La couleur vue quand `top` (parfois translucide) est posée sur `below`.
fn over(top: Hsla, below: Rgba) -> Rgba {
    let top = Rgba::from(top);
    let mix = |top_part: f32, below_part: f32| top_part * top.a + below_part * (1. - top.a);
    Rgba {
        r: mix(top.r, below.r),
        g: mix(top.g, below.g),
        b: mix(top.b, below.b),
        a: 1.,
    }
}

/// Chaque fond de l'application, avec son nom.
fn surfaces(theme: &Theme) -> Vec<(&'static str, Rgba)> {
    let page = Rgba::from(theme.background);
    let on_page = [
        ("page", theme.background),
        ("left bar", theme.sidebar),
        ("chosen in the left bar", theme.sidebar_accent),
        ("title bar", theme.title_bar),
        ("status bar", theme.status_bar),
        ("table head", theme.table_head),
        ("menu or window", theme.popover),
        ("quiet block", theme.muted),
        ("button under the pointer", theme.accent),
        ("open button", theme.secondary_active),
    ];
    let mut surfaces = on_page
        .map(|(name, color)| (name, over(color, page)))
        .to_vec();
    let menu = over(theme.popover, page);
    surfaces.push(("chosen in a menu", over(theme.list_active, menu)));
    let ticked = look::ticked_row(theme);
    for (row, ticked_row, color) in [
        ("row", "ticked row", theme.background),
        (
            "row under the pointer",
            "ticked row under the pointer",
            theme.table_hover,
        ),
        ("current row", "current ticked row", theme.table_active),
    ] {
        let below = over(color, page);
        surfaces.push((row, below));
        surfaces.push((ticked_row, over(ticked, below)));
    }
    surfaces
}

fn assert_readable(theme: &Theme, mode: &str) {
    let texts = [
        ("text", theme.foreground),
        ("quiet text", theme.muted_foreground),
        ("failed", theme.danger),
        ("link", theme.link),
        ("link under the pointer", theme.link_hover),
        ("pressed link", theme.link_active),
    ];
    let signs = [
        ("success", theme.success),
        ("running", theme.info),
        ("attention", theme.warning),
    ];
    for (surface, below) in surfaces(theme) {
        for (name, color) in texts {
            let found = contrast(over(color, below), below);
            assert!(found >= 4.5, "{mode}: {name} on {surface}: {found:.2}");
        }
        for (name, color) in signs {
            let found = contrast(over(color, below), below);
            assert!(found >= 3., "{mode}: {name} on {surface}: {found:.2}");
        }
    }
}

/// Lancer se voit autant qu'il y ait un risque ou non : les deux boutons sont pleins.
fn assert_buttons_stand_out(theme: &Theme, mode: &str) {
    let green = [
        theme.button_primary,
        theme.button_primary_hover,
        theme.button_primary_active,
    ];
    let red = [
        theme.button_danger,
        theme.button_danger_hover,
        theme.button_danger_active,
    ];
    for (name, text, colors) in [
        ("green button", theme.button_primary_foreground, green),
        ("red button", theme.button_danger_foreground, red),
    ] {
        let states = ["at rest", "under the pointer", "pressed"];
        for (state, color) in states.into_iter().zip(colors) {
            assert!(color.is_opaque(), "{mode}: {name} {state} is see-through");
            let found = contrast(text.into(), color.into());
            assert!(found >= 4.5, "{mode}: {name} {state}: {found:.2}");
        }
    }
}

/// La ligne courante du clavier et une ligne cochée se distinguent, et les deux ensemble aussi.
fn assert_rows_differ(theme: &Theme, mode: &str) {
    let rows = surfaces(theme);
    let rows: Vec<_> = rows
        .iter()
        .filter(|(name, _)| name.contains("row"))
        .collect();
    for (rank, (name, color)) in rows.iter().enumerate() {
        for (other_name, other) in &rows[rank + 1..] {
            assert_ne!(color, other, "{mode}: {name} looks like {other_name}");
        }
    }
}

/// Un menu ou une fenêtre se détache de la page. Dans le sombre une ombre ne se voit pas : c'est leur fond
/// qui est plus clair. Dans le clair ils sont blancs comme la page : un menu s'y détache par son ombre.
fn assert_layers_stand_out(theme: &Theme, mode: &str) {
    let page = Rgba::from(theme.background);
    let layer = over(theme.popover, page);
    let behind_a_window = contrast(layer, over(theme.overlay, page));
    assert!(
        behind_a_window >= 1.1,
        "{mode}: window: {behind_a_window:.2}"
    );
    if theme.is_dark() {
        let behind_a_menu = contrast(layer, page);
        assert!(behind_a_menu >= 1.1, "{mode}: menu: {behind_a_menu:.2}");
    }
}

fn open_look(cx: &mut App) {
    gpui_kit::init(cx);
    look::install(cx).expect("fonts and themes");
}

#[gpui_kit::test]
fn tout_se_lit_en_clair_et_en_sombre(cx: &mut TestAppContext) {
    cx.update(|cx| {
        open_look(cx);
        for (choice, mode) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
            look::show(choice, WindowAppearance::Light, cx);
            assert_eq!(cx.theme().is_dark(), choice == ThemeChoice::Dark);
            assert_readable(cx.theme(), mode);
            assert_buttons_stand_out(cx.theme(), mode);
            assert_rows_differ(cx.theme(), mode);
            assert_layers_stand_out(cx.theme(), mode);
        }
    });
}

#[gpui_kit::test]
fn sans_choix_le_theme_suit_le_systeme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        open_look(cx);
        look::show(ThemeChoice::System, WindowAppearance::Dark, cx);
        assert!(cx.theme().is_dark());
        look::show(ThemeChoice::System, WindowAppearance::Light, cx);
        assert!(!cx.theme().is_dark());
        look::show(ThemeChoice::Light, WindowAppearance::Dark, cx);
        assert!(!cx.theme().is_dark());
    });
}

#[gpui_kit::test]
fn les_polices_et_le_contour_du_clavier_sont_ceux_de_l_application(cx: &mut TestAppContext) {
    cx.update(|cx| {
        open_look(cx);
        for choice in [ThemeChoice::Light, ThemeChoice::Dark] {
            look::show(choice, WindowAppearance::Light, cx);
            assert_eq!(cx.theme().font_family.as_ref(), "Inter");
            assert_eq!(cx.theme().mono_font_family.as_ref(), "JetBrains Mono");
            // Pas de halo autour d'un contrôle : c'est son propre bord qui change.
            assert!(!cx.theme().focus_ring);
        }
    });
}

#[test]
fn chaque_dessin_employe_existe() {
    for path in [
        "brand/gear.svg",
        "brand/core.svg",
        "brand/gear-small.svg",
        "brand/core-small.svg",
    ] {
        assert!(AppAssets.load(path).unwrap().is_some(), "{path}");
    }
    for name in [
        "arrow-down-wide-narrow",
        "arrow-up-right",
        "building-2",
        "check",
        "chevron-down",
        "circle-alert",
        "circle-check",
        "circle-dashed",
        "circle-slash",
        "circle-x",
        "clock",
        "list-filter",
        "lock",
        "log-out",
        "moon",
        "play",
        "refresh-cw",
        "search",
        "sun",
        "triangle-alert",
    ] {
        let path = format!("icons/{name}.svg");
        assert!(AppAssets.load(&path).unwrap().is_some(), "{path}");
    }
    assert!(
        AppAssets
            .load("brand/unknown.svg")
            .unwrap_or_default()
            .is_none()
    );
}

/// Les mêmes paliers et les mêmes arrondis que le site (`relativeTime`, `repo-row.ts`), en plus court.
#[test]
fn l_age_s_ecrit_en_quelques_lettres() {
    let now: Timestamp = "2025-07-01T12:00:00Z".parse().expect("a date");
    let (minute, hour, day) = (60, 3_600, 86_400);
    for (seconds, written) in [
        (0, "just now"),
        (59, "just now"),
        (minute, "1 min ago"),
        (minute * 3 / 2, "1 min ago"),
        (minute * 3 / 2 + 1, "2 min ago"),
        (hour - 1, "60 min ago"),
        (hour, "1 h ago"),
        (day - 1, "24 h ago"),
        (day, "1 day ago"),
        (day * 6, "6 days ago"),
        (day * 7, "1 week ago"),
        (day * 14, "2 weeks ago"),
        (day * 30, "1 month ago"),
        (day * 300, "10 months ago"),
        (day * 365, "1 year ago"),
        (day * 800, "2 years ago"),
        // L'horloge de cet ordinateur retarde sur celle de GitHub.
        (-minute * 5, "just now"),
    ] {
        let then = now - SignedDuration::from_secs(seconds);
        assert_eq!(ago(then, now), written, "{seconds} s");
    }
}
