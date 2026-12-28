//! Chaque écran, dessiné pour de vrai hors de toute fenêtre, en clair et en sombre : rien n'est vide, et
//! les deux thèmes diffèrent.
//!
//! `EASYACTIONS_PICTURES=<dossier> cargo test --test pictures` garde les images pour les regarder.

mod run_scenes;
mod scenes;
#[path = "../support/mod.rs"]
mod support;

use std::{
    collections::HashSet,
    env, fs,
    future::Future,
    hash::Hash,
    path::{Path, PathBuf},
    pin::pin,
    sync::Arc,
    task,
    time::Duration,
};

use easyactions_desktop::{
    config::{Preferences, ThemeChoice},
    screens::{
        self,
        frame::{Frame, Startup},
        look::AppAssets,
    },
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ElementId, HeadlessAppContext, Pixels, Point, Rgba,
    Size, Window, WindowBounds, WindowOptions, component::ActiveTheme, platform, point, px, size,
    test::TestWindowExt,
};
use run_scenes::RUN_SCENES;
use scenes::{ENTRANCE_SCENES, WORK_SCENES};
use support::{
    answers::ready_server,
    computer::{Computer, Vault},
    fake_server::FakeServer,
};

/// La taille à l'ouverture, la moitié d'un écran, et la plus petite possible.
const SIZES: [Size<Pixels>; 3] = [
    size(px(1180.), px(760.)),
    size(px(940.), px(760.)),
    size(px(720.), px(480.)),
];
const KEPT: &str = "pipliner_session=kept-session";
/// Moins de couleurs que cela entre les deux barres, et il manque le texte ou les dessins.
const FEWEST_COLORS: usize = 40;
const BARS_HEIGHT: usize = 40;

/// Une fenêtre qu'on ne voit pas, devant un serveur local.
struct Studio {
    cx: HeadlessAppContext,
    window_size: Size<Pixels>,
    server: FakeServer,
    computer: Computer,
    window: Option<AnyWindowHandle>,
}

impl Studio {
    fn new(theme: ThemeChoice, window_size: Size<Pixels>) -> Self {
        let mut cx = HeadlessAppContext::with_platform(
            platform::current_platform(true).text_system(),
            Arc::new(AppAssets),
            platform::current_headless_renderer,
        );
        cx.update(|cx| {
            gpui_kit::init(cx);
            screens::install(cx).expect("fonts and themes");
        });
        let server = ready_server();
        let computer = Computer::with(Vault::holding(&server, KEPT));
        computer.remember(&Preferences {
            theme,
            ..Preferences::default()
        });
        Self {
            cx,
            window_size,
            server,
            computer,
            window: None,
        }
    }

    fn open(&mut self) {
        let startup = self.computer.startup(Ok(self.server.address()));
        self.open_with(startup);
    }

    fn open_with(&mut self, startup: Startup) {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Default::default(),
                size: self.window_size,
            })),
            focus: false,
            show: false,
            ..Default::default()
        };
        let build =
            |window: &mut Window, cx: &mut App| cx.new(|cx| Frame::new(startup, window, cx));
        let opening = self
            .cx
            .update(|cx| gpui_kit::open_window(options, cx, build));
        self.cx.run_until_parked();
        let mut opening = pin!(opening);
        let mut waiting = task::Context::from_waker(task::Waker::noop());
        self.window = match opening.as_mut().poll(&mut waiting) {
            task::Poll::Ready(opened) => Some(opened.expect("a window").0),
            task::Poll::Pending => panic!("the window did not open"),
        };
    }

    fn act(&mut self, act: impl FnOnce(&mut Window, &mut App)) {
        self.act_only(act);
        // Une coche se dessine en un dixième de seconde.
        self.let_time_pass(Duration::from_secs(1));
    }

    fn let_time_pass(&mut self, time: Duration) {
        self.cx.run_until_parked();
        self.cx.advance_clock(time);
        self.cx.run_until_parked();
    }

    /// Laisse en suspens ce que l'action a lancé.
    fn act_only(&mut self, act: impl FnOnce(&mut Window, &mut App)) {
        let window = self.window.expect("an open window");
        let done = self.cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx);
        });
        done.expect("an open window");
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        self.act(|window, cx| window.click(id, cx));
    }

    fn press(&mut self, key: &str) {
        self.act(|window, cx| window.press(key, cx));
    }

    fn type_text(&mut self, text: &str) {
        self.act(|window, cx| window.input(text, cx));
    }

    /// Un point du fond de la question ou des résultats, s'ils sont ouverts, et la couleur qu'il doit
    /// avoir : celle des menus, qui se détache de la page (`look.rs`).
    fn dialog_background(&mut self) -> Option<(Point<Pixels>, [u8; 3])> {
        let window = self.window.expect("an open window");
        let found = self.cx.update_window(window, |_, window, cx| {
            // Le nom que gpui-kit donne à la fenêtre elle-même, sans ce qu'elle assombrit.
            let corner = window.try_find("surface")?.bounds().origin;
            let color = Rgba::from(cx.theme().popover);
            let color = [color.r, color.g, color.b].map(|part| (part * 255.).round() as u8);
            Some((corner + point(px(12.), px(12.)), color))
        });
        found.expect("an open window")
    }
}

/// Son nom, et ce qu'il faut faire pour y arriver.
type Scene = (&'static str, fn(&mut Studio));

/// S'arrête dès que le compte y est : une image a près d'un million de points.
fn is_drawn<Pixel: Copy + Eq + Hash>(
    rows: impl Iterator<Item = impl Iterator<Item = Pixel>>,
) -> bool {
    let mut colors = HashSet::new();
    let mut last = None;
    for pixel in rows.flatten() {
        if last != Some(pixel) && colors.insert(pixel) && colors.len() >= FEWEST_COLORS {
            return true;
        }
        last = Some(pixel);
    }
    false
}

fn draw((name, act): Scene, window_size: Size<Pixels>, folder: Option<&Path>) {
    let themes = [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")];
    let pictures = themes.map(|(theme, theme_name)| {
        let mut studio = Studio::new(theme, window_size);
        act(&mut studio);
        let window = studio.window.expect("an open window");
        let picture = studio.cx.capture_screenshot(window).expect("a picture");
        if let Some(folder) = folder {
            let width = f32::from(window_size.width);
            let file = folder.join(format!("{name}-{width}-{theme_name}.png"));
            picture.save(file).expect("the picture's file");
        }
        let last_row = picture.height() as usize - BARS_HEIGHT;
        let content = picture.rows().take(last_row).skip(BARS_HEIGHT);
        assert!(is_drawn(content), "{name} is almost empty in {theme_name}");
        if let Some((place, color)) = studio.dialog_background() {
            let scale = picture.width() as f32 / f32::from(window_size.width);
            let [x, y] = [place.x, place.y].map(|part| (f32::from(part) * scale) as u32);
            let drawn = &picture.get_pixel(x, y).0[..3];
            assert_eq!(
                drawn, color,
                "{name}: the window's background in {theme_name}"
            );
        }
        picture
    });
    assert!(
        pictures[0] != pictures[1],
        "{name} looks the same in light and dark"
    );
}

fn main() {
    let folder = env::var_os("EASYACTIONS_PICTURES").map(PathBuf::from);
    if let Some(folder) = &folder {
        fs::create_dir_all(folder).expect("the pictures' folder");
    }
    let wanted = env::args().skip(1).find(|word| !word.starts_with('-'));
    // Ce qui précède le travail est au milieu de la fenêtre, quelle que soit sa taille.
    let entrance = ENTRANCE_SCENES.map(|scene| (scene, &SIZES[..2]));
    let work = WORK_SCENES.into_iter().chain(RUN_SCENES);
    let work = work.map(|scene| (scene, &SIZES[..]));
    for (scene, sizes) in entrance.into_iter().chain(work) {
        let (name, _) = scene;
        if wanted.as_ref().is_some_and(|word| !name.contains(word)) {
            continue;
        }
        for window_size in sizes {
            draw(scene, *window_size, folder.as_deref());
        }
        println!("picture {name} ... ok");
    }
}
