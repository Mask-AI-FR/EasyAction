//! Le travail, une fois la session ouverte : les organisations à gauche, les dépôts à droite.

mod left_bar;

use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels, Render, Styled, Task,
    Window, actions,
    component::{
        button::{Button, ButtonVariants},
        h_flex, window_paddings,
    },
    div,
    prelude::FluentBuilder,
    px,
};

use crate::{
    run_tracker::RunTracker,
    screens::{
        elements::{Page, Patience, web_page},
        memory::Memory,
        repositories::{RepoBook, Repositories},
        results::Results,
        sign_out::SignOut,
    },
    server_api::{ApiFailure, Gate, ServerApi},
    server_types::{OrgsBody, SessionBody},
};

actions!(easyactions, [Find, Refresh, Run]);

const KEY_CONTEXT: &str = "Workspace";
/// Le trait d'un pixel que gpui-kit dessine de chaque côté de la fenêtre.
const WINDOW_BORDERS: Pixels = px(2.);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("f5", Refresh, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-f", Find, Some(KEY_CONTEXT)),
        KeyBinding::new("ctrl-enter", Run, Some(KEY_CONTEXT)),
    ]);
}

/// Ce que tous les écrans du travail emploient.
pub struct Tools {
    pub api: Arc<ServerApi>,
    pub memory: Entity<Memory>,
    pub sign_out: Entity<SignOut>,
}

enum Orgs {
    Waiting(Entity<Patience>),
    Failed(ApiFailure),
    Listed(OrgsBody),
}

pub struct Workspace {
    tools: Tools,
    session: SessionBody,
    orgs: Orgs,
    current_org: Option<String>,
    /// La lecture en cours. La détruire l'abandonne.
    reading: Option<Task<()>>,
    repositories: Entity<Repositories>,
    tracker: Entity<RunTracker>,
    results: Entity<Results>,
    focus_handle: FocusHandle,
}

impl EventEmitter<Gate> for Workspace {}

/// Les dépôts dès qu'une organisation est ouverte.
impl Focusable for Workspace {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.current_org.is_some() {
            self.repositories.focus_handle(cx)
        } else {
            self.focus_handle.clone()
        }
    }
}

impl Workspace {
    pub fn new(
        tools: Tools,
        session: SessionBody,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&tools.sign_out, |_, _, cx| cx.notify()).detach();
        let limits = session.limits.clone();
        let tracker = cx.new(|cx| RunTracker::new(tools.api.clone(), limits, cx));
        let results = cx.new(|cx| Results::new(tools.api.clone(), tracker.clone(), cx));
        let (api, memory) = (tools.api.clone(), tools.memory.clone());
        let book = cx.new(|_| RepoBook::new(api, memory, tracker.clone()));
        let repositories = cx.new(|cx| Repositories::new(book, results.clone(), window, cx));
        cx.subscribe(&tracker, |this, _, gate, cx| this.stop(*gate, cx))
            .detach();
        cx.subscribe(&results, |this, _, gate: &Gate, cx| this.stop(*gate, cx))
            .detach();
        cx.subscribe(&repositories, |this, _, gate, cx| this.stop(*gate, cx))
            .detach();
        cx.observe(&results, |_, _, cx| cx.notify()).detach();
        cx.observe_in(&repositories, window, |this, _, window, cx| {
            this.settle_focus(window, cx);
            cx.notify();
        })
        .detach();
        let focus_handle = cx.focus_handle();
        cx.on_focus(&focus_handle, window, Self::settle_focus)
            .detach();
        let remembered = tools.memory.read(cx).preferences().last_org.clone();
        let mut this = Self {
            tools,
            session,
            orgs: Orgs::Waiting(cx.new(Patience::new)),
            current_org: None,
            reading: None,
            repositories,
            tracker,
            results,
            focus_handle,
        };
        this.show_org(remembered, cx);
        this.read_orgs(cx);
        this
    }

    /// La même personne est de retour, avec une session neuve.
    pub fn resume(&mut self, session: SessionBody, cx: &mut Context<Self>) {
        let limits = session.limits.clone();
        self.session = session;
        self.tracker
            .update(cx, |tracker, cx| tracker.resume(limits, cx));
        self.repositories.update(cx, Repositories::refresh);
        self.read_orgs(cx);
    }

    /// Ce qui a été lancé d'ici.
    pub fn results(&self) -> &Entity<Results> {
        &self.results
    }

    pub fn current_org(&self) -> Option<&str> {
        self.current_org.as_deref()
    }

    /// De quand date ce qui est à l'écran.
    pub fn freshness(&self, cx: &App) -> Option<String> {
        self.repositories.read(cx).freshness(cx)
    }

    fn open_org(&mut self, login: &str, cx: &mut Context<Self>) {
        self.show_org(Some(login.to_owned()), cx);
        self.tools.memory.update(cx, |memory, cx| {
            memory.change(|choices| choices.last_org = Some(login.to_owned()), cx);
        });
    }

    fn show_org(&mut self, org: Option<String>, cx: &mut Context<Self>) {
        self.repositories
            .update(cx, |view, cx| view.open_org(org.as_deref(), cx));
        self.current_org = org;
        cx.notify();
    }

    /// Les organisations ne se redemandent pas tant que la demande d'avant n'a pas abouti : une touche tenue
    /// enfoncée se répète trente fois par seconde. Les dépôts font de même.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.reading.is_none() {
            self.read_orgs(cx);
        }
        self.repositories.update(cx, Repositories::refresh);
    }

    /// Celles qu'on connaît restent à l'écran en attendant.
    fn read_orgs(&mut self, cx: &mut Context<Self>) {
        let is_known = matches!(&self.orgs, Orgs::Listed(body) if !body.orgs.is_empty());
        if !is_known {
            self.orgs = Orgs::Waiting(cx.new(Patience::new));
        }
        let reading = self.tools.api.ask(cx, |api| api.orgs());
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = reading.await;
            // Une erreur ici : la fenêtre s'est fermée entre-temps.
            let _ = this.update(cx, |this, cx| this.receive_orgs(answer, cx));
        }));
        cx.notify();
    }

    fn receive_orgs(&mut self, answer: Result<OrgsBody, ApiFailure>, cx: &mut Context<Self>) {
        self.reading = None;
        match answer {
            Ok(body) => {
                let logins = body.orgs.iter().map(|org| org.login.as_str());
                let current = default_org(logins, self.current_org());
                self.orgs = Orgs::Listed(body);
                self.show_org(current, cx);
            }
            Err(failure) => self.keep_orgs(failure, cx),
        }
        cx.notify();
    }

    /// ÉCHEC OUVERT : la liste déjà lue et l'organisation ouverte restent, car on peut continuer à y
    /// travailler. S'il en manque, la barre de gauche le dit.
    fn keep_orgs(&mut self, failure: ApiFailure, cx: &mut Context<Self>) {
        if let Some(gate) = failure.gate() {
            self.stop(gate, cx);
        } else if !matches!(self.orgs, Orgs::Listed(_)) {
            self.orgs = Orgs::Failed(failure);
        }
    }

    /// Plus rien ne part tant que la session n'est pas refaite. Un lancement déjà en route, lui, va au bout :
    /// sa réponse dit ce qui est parti.
    fn stop(&mut self, gate: Gate, cx: &mut Context<Self>) {
        self.reading = None;
        self.tracker.update(cx, |tracker, _| tracker.pause());
        self.repositories.update(cx, Repositories::pause);
        cx.emit(gate);
    }

    /// Le clavier suit ce qui occupe la place : les dépôts, ou le message quand aucune organisation n'est
    /// ouverte.
    fn settle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let left_behind = if self.current_org.is_some() {
            self.focus_handle.is_focused(window)
        } else {
            let repositories = self.repositories.focus_handle(cx);
            repositories.contains_focused(window, cx)
        };
        if left_behind {
            self.focus_handle(cx).focus(window, cx);
        }
    }

    /// La place que la fenêtre laisse à la liste, à droite de la barre.
    fn fit_repositories(&self, window: &Window, cx: &mut Context<Self>) {
        let around = window_paddings(window);
        let taken = around.left + around.right + WINDOW_BORDERS + left_bar::WIDTH;
        let width = window.viewport_size().width - taken;
        self.repositories.update(cx, |view, _| view.fit(width));
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.current_org.is_some() {
            return self.repositories.clone().into_any_element();
        }
        let reload =
            Button::new("reload")
                .label("Reload")
                .on_click(cx.listener(|this, _, window, cx| {
                    // Le bouton va disparaître.
                    this.focus_handle.focus(window, cx);
                    this.read_orgs(cx);
                }));
        match &self.orgs {
            Orgs::Waiting(patience) => patience.clone().into_any_element(),
            Orgs::Failed(failure) => Page::new(failure.heading())
                .text(failure.advice())
                .child(h_flex().child(reload.primary()))
                .into_any_element(),
            Orgs::Listed(body) => no_organization(body, reload).into_any_element(),
        }
    }
}

fn no_organization(body: &OrgsBody, reload: Button) -> impl IntoElement {
    let install = body.install_url.as_deref().and_then(web_page).map(|page| {
        Button::new("install-app")
            .primary()
            .label("Install the app")
            .on_click(move |_, _, cx| cx.open_url(&page))
    });
    Page::new("No organization yet")
        .text(
            "Install the GitHub App on your organization (on GitHub: the app's page, then Install \
             App), then come back here.",
        )
        .child(
            h_flex()
                .gap_2()
                .when_some(install, ParentElement::child)
                .child(reload.outline()),
        )
}

/// L'organisation ouverte au départ, comme sur le site (`domain/defaultOrg.ts`) : la dernière ouverte si
/// elle est encore dans la liste (GitHub ne distingue pas la casse), sinon la première.
pub fn default_org<'a>(
    logins: impl Iterator<Item = &'a str> + Clone,
    remembered: Option<&str>,
) -> Option<String> {
    let is_remembered =
        |login: &&str| remembered.is_some_and(|wanted| wanted.eq_ignore_ascii_case(login));
    let found = logins.clone().find(is_remembered);
    found.or_else(|| logins.clone().next()).map(str::to_owned)
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fit_repositories(window, cx);
        div()
            .size_full()
            .flex()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                this.repositories
                    .update(cx, |view, cx| view.find(window, cx));
            }))
            .on_action(cx.listener(|this, _: &Run, _, cx| {
                this.repositories.update(cx, Repositories::run);
            }))
            .child(self.render_left_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.render_content(cx)),
            )
    }
}
