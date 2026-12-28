//! L'apparence : polices, couleurs et dessins, tous contenus dans le programme.

use std::borrow::Cow;

use gpui_kit::{
    App, AssetSource, Hsla, Pixels, Result, SharedString, WindowAppearance,
    assets::AllAssets,
    component::{Icon, Theme, ThemeMode, ThemeRegistry},
    px,
};

use crate::config::ThemeChoice;

/// Les lignes qu'on parcourt du regard. Les tailles de gpui-kit (12,25 et 10,5 px ici) tombent à côté.
pub const ROW_TEXT: Pixels = px(13.);
/// Ce qui accompagne : titres de groupes, barre du bas, précisions.
pub const SMALL_TEXT: Pixels = px(12.);

/// Une graisse par fichier : le moteur de texte n'en tire pas plusieurs d'une police variable.
const FONTS: [&[u8]; 4] = [
    include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"),
];

/// Le logo en deux dessins, repris de `app/ui/brand-mark.ts` : seul l'engrenage tourne.
const BRAND: [(&str, &[u8]); 4] = [
    (
        "brand/gear.svg",
        include_bytes!("../../assets/brand/gear.svg"),
    ),
    (
        "brand/core.svg",
        include_bytes!("../../assets/brand/core.svg"),
    ),
    (
        "brand/gear-small.svg",
        include_bytes!("../../assets/brand/gear-small.svg"),
    ),
    (
        "brand/core-small.svg",
        include_bytes!("../../assets/brand/core-small.svg"),
    ),
];

/// Les dessins de la marque, puis les icônes Lucide de gpui-kit.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match BRAND.iter().find(|(name, _)| *name == path) {
            Some((_, drawing)) => Ok(Some(Cow::Borrowed(drawing))),
            None => AllAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        AllAssets.list(path)
    }
}

/// Charge les polices et les deux thèmes, une fois, avant la première fenêtre.
pub fn install(cx: &mut App) -> Result<()> {
    cx.text_system()
        .add_fonts(FONTS.map(Cow::Borrowed).to_vec())?;
    ThemeRegistry::global_mut(cx).load_themes_from_str(include_str!("../../assets/theme.json"))?;
    let themes = ThemeRegistry::global(cx).themes().clone();
    Theme::update(cx, |theme| {
        theme.light_theme = themes["EasyActions Light"].clone();
        theme.dark_theme = themes["EasyActions Dark"].clone();
        // Pas de halo autour du contrôle atteint au clavier : c'est son propre bord qui change.
        theme.focus_ring = false;
    });
    Ok(())
}

/// Montre le thème choisi, ou celui du système (`system`) tant que rien n'est choisi.
pub fn show(choice: ThemeChoice, system: WindowAppearance, cx: &mut App) {
    Theme::change(mode_of(choice, system), None, cx);
}

/// Ce choix montre-t-il la même chose que le système ?
pub fn is_shown_by(choice: ThemeChoice, system: WindowAppearance) -> bool {
    mode_of(choice, system) == ThemeMode::from(system)
}

fn mode_of(choice: ThemeChoice, system: WindowAppearance) -> ThemeMode {
    match choice {
        ThemeChoice::System => ThemeMode::from(system),
        ThemeChoice::Light => ThemeMode::Light,
        ThemeChoice::Dark => ThemeMode::Dark,
    }
}

/// La couleur posée sur une ligne cochée. Translucide : la ligne courante et celle sous le pointeur se
/// voient au travers.
pub fn ticked_row(theme: &Theme) -> Hsla {
    theme.ring.opacity(0.07)
}

/// Icône Lucide par son nom (`git-branch`).
pub fn icon(name: &str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}
