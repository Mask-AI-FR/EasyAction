//! Le cadre : barre de titre, contenu, barre d'état. Il passe la main entre l'entrée et le travail.

use std::{path::PathBuf, rc::Rc, sync::Arc};

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, Focusable, IntoElement, ParentElement, Render,
    Styled, Window,
    component::{
        ActiveTheme, Sizable, StyledExt, TitleBar, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        label::Label,
        status_bar::StatusBar,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px,
};

use crate::{
    config::{AddressProblem, Folders, ServerAddress, ThemeChoice},
    run_tracker::Signal,
    screens::{
        elements::{brand_mark, signal_mark},
        entrance::{Entrance, EntranceEvent},
        look::{self, ROW_TEXT, SMALL_TEXT, icon},
        memory::Memory,
        notice::address_notice,
        results::{self, Summary},
        workspace::{Tools, Workspace},
    },
    server_api::{Gate, ServerApi},
    server_types::SessionBody,
    sign_in::SecretStore,
};

const PRODUCT: &str = "EasyActions";

/// Ce que le programme trouve en démarrant.
pub struct Startup {
    pub address: Result<ServerAddress, AddressProblem>,
    /// `None` : aucun dossier où retenir quoi que ce soit.
    pub folders: Option<Folders>,
    pub secrets: Rc<dyn SecretStore>,
}

/// Un serveur, et où l'on en est avec lui.
struct Visit {
    api: Arc<ServerApi>,
    entrance: Entity<Entrance>,
    /// Gardé quand la session finit : si la même personne revient, elle retrouve son travail.
    workspace: Option<Entity<Workspace>>,
    /// Le travail est à l'écran ; sinon, c'est l'entrée.
    is_open: bool,
}

pub struct Frame {
    memory: Entity<Memory>,
    visit: Result<Visit, AddressProblem>,
    settings_file: Option<PathBuf>,
}

impl Frame {
    pub fn new(startup: Startup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Startup {
            address,
            folders,
            secrets,
        } = startup;
        let (settings_file, memory_file) = folders
            .map(|folders| (folders.settings_file, folders.memory_file))
            .unzip();
        let memory = cx.new(|_| Memory::open(memory_file));
        cx.observe_window_appearance(window, |this, window, cx| this.show_theme(window, cx))
            .detach();
        let visit = address.map(|address| {
            let api = Arc::new(ServerApi::new(address));
            let entrance = cx.new(|cx| Entrance::new(api.clone(), secrets, window, cx));
            cx.subscribe_in(&entrance, window, Self::on_entrance)
                .detach();
            cx.observe(&entrance, |_, _, cx| cx.notify()).detach();
            Visit {
                api,
                entrance,
                workspace: None,
                is_open: false,
            }
        });
        let this = Self {
            memory,
            visit,
            settings_file,
        };
        // gpui dessine la fenêtre une fois avant de signaler l'apparence du système : sans cette ligne,
        // elle s'ouvre sur un éclair de l'autre couleur.
        this.show_theme(window, cx);
        window.set_window_title(PRODUCT);
        this
    }

    fn on_entrance(
        &mut self,
        _: &Entity<Entrance>,
        event: &EntranceEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EntranceEvent::Opened(session) => self.open_work(session, window, cx),
            EntranceEvent::SessionEnded => {
                self.memory.update(cx, Memory::end_session);
                self.close_work(window, cx);
            }
            EntranceEvent::SignedOut => {
                self.memory.update(cx, Memory::forget);
                self.close_work(window, cx);
                if let Ok(visit) = &mut self.visit {
                    visit.workspace = None;
                }
            }
        }
    }

    fn open_work(&mut self, session: &SessionBody, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(visit) = &mut self.visit else {
            return;
        };
        let login = &session.user.login;
        let is_back = self
            .memory
            .update(cx, |memory, cx| memory.welcome(login, cx));
        let kept = visit.workspace.take().filter(|_| is_back);
        let workspace = match kept {
            Some(workspace) => {
                workspace.update(cx, |work, cx| work.resume(session.clone(), cx));
                workspace
            }
            None => {
                let tools = Tools {
                    api: visit.api.clone(),
                    memory: self.memory.clone(),
                    sign_out: visit.entrance.read(cx).sign_out().clone(),
                };
                let workspace = cx.new(|cx| Workspace::new(tools, session.clone(), window, cx));
                cx.subscribe_in(&workspace, window, Self::on_blocked)
                    .detach();
                cx.observe_in(&workspace, window, |this, _, window, cx| {
                    this.name_window(window, cx);
                    cx.notify();
                })
                .detach();
                workspace
            }
        };
        workspace.focus_handle(cx).focus(window, cx);
        visit.workspace = Some(workspace);
        visit.is_open = true;
        self.name_window(window, cx);
        cx.notify();
    }

    fn close_work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(visit) = &mut self.visit {
            visit.is_open = false;
        }
        // Une question posée avant de se reconnecter n'attend plus de réponse après.
        window.close_all_dialogs(cx);
        self.name_window(window, cx);
        cx.notify();
    }

    fn on_blocked(
        &mut self,
        _: &Entity<Workspace>,
        gate: &Gate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Déjà à l'entrée : la réponse d'un lancement parti avant ne fait pas recommencer la connexion.
        if self.open_workspace().is_none() {
            return;
        }
        self.close_work(window, cx);
        if let Ok(visit) = &self.visit {
            visit
                .entrance
                .update(cx, |entrance, cx| entrance.reopen(*gate, window, cx));
        }
    }

    /// Le travail à l'écran, s'il y est.
    fn open_workspace(&self) -> Option<&Entity<Workspace>> {
        let visit = self.visit.as_ref().ok()?;
        visit.workspace.as_ref().filter(|_| visit.is_open)
    }

    /// Où en est ce qui a été lancé d'ici.
    fn summary(&self, cx: &App) -> Option<Summary> {
        let workspace = self.open_workspace()?.read(cx);
        workspace.results().read(cx).summary(cx)
    }

    fn current_org(&self, cx: &Context<Self>) -> Option<String> {
        let org = self.open_workspace()?.read(cx).current_org()?;
        Some(org.to_owned())
    }

    fn name_window(&self, window: &mut Window, cx: &mut Context<Self>) {
        let title = match self.current_org(cx) {
            Some(org) => format!("{org} – {PRODUCT}"),
            None => PRODUCT.to_owned(),
        };
        window.set_window_title(&title);
    }

    fn show_theme(&self, window: &mut Window, cx: &mut Context<Self>) {
        let choice = self.memory.read(cx).preferences().theme;
        look::show(choice, window.appearance(), cx);
    }

    /// Revenir à ce que le système montre, c'est le suivre de nouveau.
    fn switch_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = if cx.theme().is_dark() {
            ThemeChoice::Light
        } else {
            ThemeChoice::Dark
        };
        let choice = if look::is_shown_by(wanted, window.appearance()) {
            ThemeChoice::System
        } else {
            wanted
        };
        self.memory.update(cx, |memory, cx| {
            memory.change(|choices| choices.theme = choice, cx);
        });
        self.show_theme(window, cx);
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.current_org(cx).unwrap_or_else(|| PRODUCT.to_owned());
        let summary = self.summary(cx);
        let is_running = summary.is_some_and(|summary| summary.signal == Signal::Running);
        let (drawing, tip) = if cx.theme().is_dark() {
            ("sun", "Light theme")
        } else {
            ("moon", "Dark theme")
        };
        let theme = Button::new("theme")
            .ghost()
            .small()
            .icon(icon(drawing))
            .tooltip(tip)
            .accessibility_label(tip)
            .on_click(cx.listener(|this, _, window, cx| this.switch_theme(window, cx)));
        // Sa distance au bord est dite, et non trouvée en centrant : le dessin de l'engrenage dépasse de la
        // fenêtre, et à un demi-point près il y perdrait une ligne, donc tournerait de travers.
        let mark = div()
            .self_start()
            .mt(px(6.))
            .child(brand_mark(px(20.), is_running, cx));
        TitleBar::new()
            .child(
                h_flex()
                    .h_full()
                    .gap_2()
                    .child(mark)
                    .child(Label::new(title).text_size(ROW_TEXT).font_semibold()),
            )
            .child(h_flex().px_2().child(theme))
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(workspace) = self.open_workspace() {
            return workspace.clone().into_any_element();
        }
        match &self.visit {
            Ok(visit) => visit.entrance.clone().into_any_element(),
            Err(problem) => {
                address_notice(*problem, self.settings_file.as_deref(), cx).into_any_element()
            }
        }
    }

    fn render_status_bar(&self, visit: &Visit, cx: &Context<Self>) -> impl IntoElement {
        let origin = visit.api.address().origin();
        let host = origin.split_once("://").map_or(origin, |(_, host)| host);
        let theme = cx.theme();
        let (connection, color) = match (self.open_workspace(), visit.api.is_answering()) {
            (Some(_), true) => (format!("Connected to {host}"), Some(theme.success)),
            (Some(_), false) => (format!("{host} does not answer"), Some(theme.danger)),
            (None, _) => (host.to_owned(), None),
        };
        let dot = |color| div().flex_none().size(px(6.)).rounded_full().bg(color);
        let connection = h_flex()
            .min_w_0()
            .gap_1p5()
            .children(color.map(dot))
            .child(Label::new(connection).truncate());
        let is_kept = visit.entrance.read(cx).is_session_kept();
        let workspace = self.open_workspace();
        let freshness = workspace.and_then(|workspace| workspace.read(cx).freshness(cx));
        // Pas ses deux côtés tout faits : trop pleins, ils coupent au milieu d'un mot. Ici, le nom du
        // serveur et l'avertissement se raccourcissent, jamais ce qui tourne.
        StatusBar::new()
            .text_size(SMALL_TEXT)
            .child(connection)
            .when_some(self.summary(cx), |bar, summary| {
                bar.child(self.runs_button(summary, cx))
            })
            .child(div().flex_1())
            .when(!is_kept, |bar| {
                let text = "Sign-in not saved: your computer's secret storage does not answer";
                bar.child(Label::new(text).min_w_0().truncate())
            })
            .when_some(freshness, |bar, freshness| {
                bar.child(Label::new(freshness).flex_none())
            })
    }

    /// Les résultats, fenêtre fermée : une phrase, qui les rouvre.
    fn runs_button(&self, summary: Summary, cx: &Context<Self>) -> impl IntoElement {
        let words = h_flex()
            .gap_1p5()
            .child(signal_mark(summary.signal, cx))
            .child(Label::new(summary.text.clone()).text_size(SMALL_TEXT));
        Button::new("runs")
            .ghost()
            .xsmall()
            .tooltip("What you started from here")
            .accessibility_label(summary.text)
            .on_click(cx.listener(|this, _, window, cx| {
                if let Some(workspace) = this.open_workspace() {
                    let results = workspace.read(cx).results().clone();
                    results::open(&results, window, cx);
                }
            }))
            .child(words)
    }
}

impl Render for Frame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_title_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.render_content(cx)),
            )
            .when_some(self.visit.as_ref().ok(), |frame, visit| {
                frame.child(self.render_status_bar(visit, cx))
            })
    }
}
