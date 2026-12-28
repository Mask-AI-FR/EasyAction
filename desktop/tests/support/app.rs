//! L'application entière dans une fenêtre de test. Les tests cliquent, tapent et lisent l'écran ; ils ne
//! regardent jamais dans ses champs.

use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpStream},
    rc::Rc,
    thread,
    time::Duration,
};

use easyactions_desktop::screens::{
    self,
    frame::{Frame, Startup},
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ClipboardItem, Decorations, ElementId, Modifiers,
    MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point, Role, ScrollDelta,
    SharedString, Size, TestAppContext, Tiling, VisualTestContext, Window,
    base::{Root, test_support::texts},
    component::{ActiveTheme, Theme},
    point, px, size,
    test::{ElementSnapshot, TestEventExt, TestQueryExt, TestWindowExt},
};

use super::TemporaryFolder;

/// Ce qu'on cherche à l'écran.
#[derive(Clone, Debug)]
pub enum Target {
    Id(ElementId),
    /// Ce que gpui-kit ne laisse pas retrouver par son identifiant : par son rôle, et par le nom qu'un
    /// lecteur d'écran lui donne.
    Named(Role, SharedString),
}

impl From<&'static str> for Target {
    fn from(id: &'static str) -> Self {
        Self::Id(id.into())
    }
}

/// Une partie de la ligne d'un dépôt, par le numéro du dépôt : `("tick", 1)`.
impl From<(&'static str, u64)> for Target {
    fn from(id: (&'static str, u64)) -> Self {
        Self::Id(id.into())
    }
}

/// Une ligne de la barre de gauche.
pub fn row(name: &str) -> Target {
    Target::Named(Role::TreeItem, name.to_owned().into())
}

/// Une ligne d'un menu ouvert.
pub fn menu_item(name: &str) -> Target {
    Target::Named(Role::MenuItem, name.to_owned().into())
}

/// Une ligne d'une liste où l'on cherche.
pub fn list_item(name: &str) -> Target {
    Target::Named(Role::ListItem, name.to_owned().into())
}

/// Une organisation dans la barre de gauche.
pub fn org(login: &str) -> Target {
    row(login)
}

pub struct TestApp<'a> {
    pub cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    /// Les couleurs de la toute première image, que gpui dessine aussitôt la fenêtre construite.
    pub opened_dark: bool,
    /// Gardé tant que l'application tourne : elle écrit encore dedans.
    _computer_folder: Rc<TemporaryFolder>,
}

/// Ce qui précède le nom d'un dépôt coché.
const TICKED: &str = "Selected, ";

/// La taille à laquelle l'application s'ouvre.
pub const FULL: Size<Pixels> = size(px(1180.), px(760.));

/// De haut en bas, dans l'ordre du dessin.
pub fn visible_texts(window: &Window) -> String {
    let visible = texts(window).into_iter().filter(|text| text.visible());
    let visible: Vec<_> = visible.map(|text| text.text().to_owned()).collect();
    visible.join("\n")
}

impl<'a> TestApp<'a> {
    pub fn open(
        startup: Startup,
        window_size: Size<Pixels>,
        computer_folder: Rc<TemporaryFolder>,
        cx: &'a mut TestAppContext,
    ) -> Self {
        if !cx.has_global::<Theme>() {
            cx.update(|cx| {
                gpui_kit::init(cx);
                screens::install(cx).expect("fonts and themes");
            });
        }
        let mut opened_dark = false;
        let window = cx.open_window(window_size, |window, cx| {
            let frame = cx.new(|cx| Frame::new(startup, window, cx));
            opened_dark = cx.theme().is_dark();
            Root::new(frame, window, cx)
        });
        let window = window.into();
        let mut app = Self {
            cx,
            window,
            opened_dark,
            _computer_folder: computer_folder,
        };
        app.settle();
        app
    }

    /// Va au bout de tout ce qui est en cours, sans faire avancer l'heure.
    pub fn settle(&mut self) {
        self.cx.run_until_parked();
    }

    /// La même chose, en regardant l'écran à chaque étape : ce qui n'y passe qu'un instant se voit aussi.
    pub fn settle_watching(&mut self, mut look: impl FnMut(&mut Self)) {
        while self.cx.executor().tick() {
            look(self);
        }
    }

    pub fn let_time_pass(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.settle();
    }

    pub fn in_window<T>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> T) -> T {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                act(window, cx)
            })
            .expect("the window is open")
    }

    /// Clique puis va au bout de ce que le clic a lancé.
    #[track_caller]
    pub fn click(&mut self, target: impl Into<Target>) {
        self.click_only(target);
        self.settle();
    }

    /// Clique, et laisse en suspens ce que le clic a lancé.
    #[track_caller]
    pub fn click_only(&mut self, target: impl Into<Target>) {
        let target = target.into();
        let found = self.find(target.clone()).filter(ElementSnapshot::visible);
        let Some(element) = found else {
            panic!("no {target:?} on screen: {}", self.screen());
        };
        self.in_window(|window, cx| match target {
            Target::Id(id) => window.click(id, cx),
            Target::Named(..) => {
                let place = element.bounds().center();
                window.pointer_move(place, None, cx);
                window.pointer_down(place, MouseButton::Left, cx);
                window.pointer_up(place, MouseButton::Left, cx);
            }
        });
    }

    /// Clique à cet endroit : `[1]`, ou `[1, 2]` pour un double clic, dont le deuxième arrive sur la même
    /// image.
    pub fn click_at(&mut self, position: Point<Pixels>, ranks: &[usize]) {
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        self.in_window(|window, cx| {
            for &click_count in ranks {
                let down = MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                    first_mouse: false,
                };
                let up = MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                };
                window.dispatch_event(PlatformInput::MouseDown(down), cx);
                window.dispatch_event(PlatformInput::MouseUp(up), cx);
            }
        });
    }

    pub fn press(&mut self, key: &str) {
        self.press_only(key);
        self.settle();
    }

    /// Appuie sur une touche, et laisse en suspens ce qu'elle a lancé.
    pub fn press_only(&mut self, key: &str) {
        self.in_window(|window, cx| window.press(key, cx));
    }

    /// Fait défiler la liste des dépôts, vers le bas si `rows` est positif.
    pub fn scroll_rows(&mut self, rows: i16) {
        let distance = point(px(0.), px(-34.) * f32::from(rows));
        self.in_window(|window, cx| window.scroll("table", ScrollDelta::Pixels(distance), cx));
        self.settle();
    }

    pub fn type_text(&mut self, text: &str) {
        self.in_window(|window, cx| window.input(text, cx));
        self.settle();
    }

    pub fn paste(&mut self, text: &str) {
        let copied = ClipboardItem::new_string(text.to_owned());
        self.cx.write_to_clipboard(copied);
        self.press("ctrl-v");
    }

    pub fn window_title(&mut self) -> Option<String> {
        VisualTestContext::from_window(self.window, self.cx).window_title()
    }

    pub fn find(&mut self, target: impl Into<Target>) -> Option<ElementSnapshot> {
        let target = target.into();
        self.in_window(|window, _| match target {
            Target::Id(id) => window.try_find(id),
            Target::Named(role, name) => window
                .find_all_by_label(&name)
                .into_iter()
                .find(|element| element.role() == Some(role)),
        })
    }

    /// Les lignes visibles d'une sorte (`Role::Row` : les dépôts), telles qu'un lecteur d'écran les dit.
    pub fn names(&mut self, role: Role) -> Vec<String> {
        self.in_window(|window, _| {
            let visible = window.find_all_by_role(role).into_iter();
            let visible = visible.filter(ElementSnapshot::visible);
            visible
                .filter_map(|element| element.label().map(str::to_owned))
                .collect()
        })
    }

    pub fn rows(&mut self) -> Vec<String> {
        self.names(Role::Row)
    }

    /// Les noms des dépôts à l'écran, dans l'ordre.
    pub fn repo_names(&mut self) -> Vec<String> {
        let first_word = |row: &str| row.split(", ").next().unwrap_or_default().to_owned();
        let rows = self.rows();
        let rows = rows.iter().map(|row| row.trim_start_matches(TICKED));
        rows.map(first_word).collect()
    }

    /// Ceux dont la case est cochée.
    pub fn ticked(&mut self) -> Vec<String> {
        let rows = self.rows();
        let ticked = rows.iter().filter_map(|row| row.strip_prefix(TICKED));
        ticked
            .filter_map(|row| row.split(", ").next().map(str::to_owned))
            .collect()
    }

    /// Le bouton qui lance répond-il ? gpui-kit dit seulement quand un bouton est éteint.
    pub fn can_run(&mut self) -> bool {
        let button = self.find("run").expect("the button");
        button.disabled() != Some(true)
    }

    pub fn has(&mut self, target: impl Into<Target>) -> bool {
        self.find(target).is_some_and(|element| element.visible())
    }

    /// Le nom d'un bouton : ce qu'on y lit, ou ce qu'un lecteur d'écran en dit.
    pub fn name_of(&mut self, target: impl Into<Target>) -> Option<String> {
        self.find(target)?.label().map(str::to_owned)
    }

    /// La fenêtre posée sur l'application porte ce titre.
    #[track_caller]
    pub fn assert_dialog(&mut self, title: &str) {
        assert_eq!(self.names(Role::Dialog), [title]);
    }

    #[track_caller]
    pub fn assert_no_dialog(&mut self) {
        assert_eq!(self.names(Role::Dialog), [] as [&str; 0]);
    }

    /// Tous les textes visibles.
    pub fn screen(&mut self) -> String {
        self.in_window(|window, _| visible_texts(window))
    }

    /// Regarde l'image déjà à l'écran, sans en demander une nouvelle.
    pub fn as_it_stands<T>(&mut self, look: impl FnOnce(&Window) -> T) -> T {
        self.cx
            .update_window(self.window, |_, window, _| look(window))
            .expect("the window is open")
    }

    pub fn reads(&mut self, text: &str) -> bool {
        self.screen().contains(text)
    }

    /// La place que prend ce texte, même s'il y est coupé.
    #[track_caller]
    pub fn place_of(&mut self, text: &str) -> Bounds<Pixels> {
        let found = self.in_window(|window, _| {
            let mut texts = texts(window).into_iter();
            texts.find(|shown| shown.text() == text)
        });
        let Some(found) = found else {
            panic!("{text:?} is not on screen: {}", self.screen());
        };
        found.bounds()
    }

    /// Le bureau laisse l'application dessiner son cadre : une ombre et un trait autour de la fenêtre.
    pub fn draw_own_frame(&mut self) {
        let tiling = Tiling::default();
        self.cx
            .simulate_window_decorations_change(self.window, Decorations::Client { tiling });
        self.settle();
    }

    /// La taille du dessin de l'engrenage, sur un écran de cette échelle.
    pub fn gear_size_at(&mut self, scale: f32) -> Size<Pixels> {
        self.cx
            .simulate_window_scale_factor_change(self.window, scale);
        self.in_window(|_, _| ());
        let mut window = VisualTestContext::from_window(self.window, self.cx);
        window.debug_bounds("gear").expect("the gear").size
    }

    #[track_caller]
    pub fn assert_reads(&mut self, text: &str) {
        let screen = self.screen();
        assert!(
            screen.contains(text),
            "{text:?} is not on screen:\n{screen}"
        );
    }

    #[track_caller]
    pub fn assert_hides(&mut self, text: &str) {
        let screen = self.screen();
        assert!(!screen.contains(text), "{text:?} is on screen:\n{screen}");
    }

    /// Joue le navigateur jusqu'à sa réponse : `answer` suit le défi dans l'adresse de retour
    /// (`code=…` ou `error=…`).
    pub fn come_back_from_browser(&mut self, answer: &str) {
        let page = self.cx.opened_url().expect("a page opened in the browser");
        let value_of = |name: &str| {
            let (_, question) = page.split_once('?').expect("a question");
            let mut pairs = question.split('&').filter_map(|pair| pair.split_once('='));
            let found = pairs.find(|(written, _)| *written == name);
            found.expect("a value").1.to_owned()
        };
        let port: u16 = value_of("port").parse().expect("a port");
        let request = format!(
            "GET /signed-in?challenge={}&{answer} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            value_of("challenge")
        );
        let browser = thread::spawn(move || {
            let mut stream =
                TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("the app listens");
            stream
                .write_all(request.as_bytes())
                .expect("the request leaves");
            let _ = stream.read_to_end(&mut Vec::new());
        });
        for _ in 0..2_000 {
            if browser.is_finished() {
                browser.join().expect("the browser's thread");
                // Le temps que l'application remarque la réponse qu'elle vient de donner.
                self.let_time_pass(Duration::from_millis(50));
                return;
            }
            self.let_time_pass(Duration::from_millis(50));
            thread::sleep(Duration::from_millis(1));
        }
        panic!("the app never answered the browser");
    }
}
