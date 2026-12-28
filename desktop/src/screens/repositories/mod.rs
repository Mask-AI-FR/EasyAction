//! Les dépôts de l'organisation ouverte : on cherche, on coche, on lance.

mod action_bar;
mod book;
mod branch_list;
mod cells;
mod pipeline_menu;
pub mod query;
pub mod read_queue;
mod row;
mod table;
mod toolbar;

use std::time::Duration;

use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels, Render, Styled, Task,
    Window, actions,
    component::{
        FocusableExt, Sizable, Size,
        button::ButtonVariants,
        h_flex,
        input::{InputEvent, InputState},
        table::DataTable,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px,
};

pub use self::book::RepoBook;
use self::{
    book::BookEvent,
    query::{RepoQuery, query_repos},
    table::{RepoTable, Table},
    toolbar::authorize_button,
};
use crate::{
    run_tracker::now,
    screens::{
        elements::{Page, Patience, ago},
        look::ROW_TEXT,
        results::{Results, Sent},
    },
    server_api::{ApiFailure, Gate},
};

actions!(easyactions, [TickRow]);

const KEY_CONTEXT: &str = "Repositories";
/// Les âges affichés avancent d'eux-mêmes, et ce qui court se relit.
const KEEPS_UP_EVERY: Duration = Duration::from_secs(30);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "space",
        TickRow,
        Some("Repositories > DataTable"),
    )]);
}

pub struct Repositories {
    book: Entity<RepoBook>,
    table: Entity<Table>,
    search: Entity<InputState>,
    query: RepoQuery,
    /// Ce qui a été lancé d'ici.
    results: Entity<Results>,
    width: Pixels,
    patience: Entity<Patience>,
    focus_handle: FocusHandle,
    #[expect(dead_code, reason = "la détruire arrêterait l'horloge")]
    clock: Task<()>,
}

impl EventEmitter<Gate> for Repositories {}

/// Le tableau dès qu'il y en a un.
impl Focusable for Repositories {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.has_table(cx) {
            self.table.focus_handle(cx)
        } else {
            self.focus_handle.clone()
        }
    }
}

impl Repositories {
    pub fn new(
        book: Entity<RepoBook>,
        results: Entity<Results>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Find a repository")
                .clean_on_escape()
        });
        let focus_handle = cx.focus_handle();
        cx.subscribe_in(&book, window, Self::on_book).detach();
        cx.observe_in(&book, window, |this, _, window, cx| {
            this.settle_focus(window, cx);
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&search, window, Self::on_search).detach();
        cx.subscribe(&results, |this, _, Sent(repos), cx| {
            this.book.update(cx, |book, cx| book.tick(repos, false, cx));
        })
        .detach();
        cx.on_focus(&focus_handle, window, Self::settle_focus)
            .detach();
        Self {
            table: RepoTable::open(book.clone(), cx.weak_entity(), window, cx),
            book,
            search,
            query: RepoQuery::default(),
            results,
            width: px(0.),
            patience: cx.new(Patience::new),
            focus_handle,
            clock: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(KEEPS_UP_EVERY).await;
                    if this.update(cx, Self::keep_up).is_err() {
                        return;
                    }
                }
            }),
        }
    }

    pub fn open_org(&mut self, org: Option<&str>, cx: &mut Context<Self>) {
        self.book.update(cx, |book, cx| book.open(org, cx));
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let book = self.book.read(cx);
        if book.list().is_none() && !book.is_updating() {
            self.patience = cx.new(Patience::new);
        }
        self.book.update(cx, RepoBook::refresh);
    }

    /// L'heure a passé.
    fn keep_up(&mut self, cx: &mut Context<Self>) {
        self.book.update(cx, RepoBook::keep_up);
        cx.notify();
    }

    /// La session est à refaire : plus rien ne part, et ce qui est coché reste.
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        self.book.update(cx, |book, _| book.pause());
        self.close_branches(cx);
    }

    /// La place que le travail laisse à la liste.
    pub fn fit(&mut self, width: Pixels) {
        self.width = width;
    }

    /// Met le curseur dans la recherche, son texte sélectionné : on tape, il est remplacé.
    pub fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_table(cx) {
            return;
        }
        self.close_branches(cx);
        self.search.update(cx, |search, cx| {
            search.focus(window, cx);
            search.select_all(window, cx);
        });
    }

    /// De quand date ce qui est à l'écran.
    pub fn freshness(&self, cx: &App) -> Option<String> {
        let book = self.book.read(cx);
        let updated_at = book.updated_at()?;
        Some(if book.is_updating() {
            "Updating…".to_owned()
        } else {
            format!("Updated {}", ago(updated_at, now(cx)))
        })
    }

    fn on_book(
        &mut self,
        _: &Entity<RepoBook>,
        event: &BookEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            BookEvent::Opened => self.start_over(window, cx),
            BookEvent::Listed => {
                let shown = self.matching(cx);
                self.table
                    .update(cx, |table, cx| RepoTable::renew(table, shown, cx));
            }
            BookEvent::Prepared => self.ask(window, cx),
            BookEvent::Interrupted(gate) => cx.emit(*gate),
        }
    }

    /// Une autre organisation : ni la recherche, ni les filtres, ni la place dans la liste n'y ont de sens.
    fn start_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query = RepoQuery::default();
        self.empty_search(window, cx);
        if self.focus_handle.contains_focused(window, cx) {
            // Le tableau s'en va avec le clavier.
            self.focus_handle.focus(window, cx);
        }
        self.table = RepoTable::open(self.book.clone(), cx.weak_entity(), window, cx);
        self.patience = cx.new(Patience::new);
    }

    fn on_search(
        &mut self,
        search: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let text = search.read(cx).value().to_string();
                self.change_query(|query| query.search = text, cx);
            }
            // `Ctrl Entrée` traverse le champ jusqu'au raccourci qui lance.
            InputEvent::PressEnter {
                secondary: true, ..
            }
            | InputEvent::Focus
            | InputEvent::Blur => {}
            InputEvent::PressEnter { .. } => self.go_to_first_row(window, cx),
        }
    }

    fn change_query(&mut self, change: impl FnOnce(&mut RepoQuery), cx: &mut Context<Self>) {
        change(&mut self.query);
        let shown = self.matching(cx);
        self.table
            .update(cx, |table, cx| RepoTable::start_over(table, shown, cx));
        cx.notify();
    }

    fn matching(&self, cx: &App) -> Vec<usize> {
        let list = self.book.read(cx).list();
        list.map_or_else(Vec::new, |list| query_repos(&list.repos, &self.query))
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.empty_search(window, cx);
        let sort = self.query.sort;
        let unfiltered = RepoQuery {
            sort,
            ..RepoQuery::default()
        };
        self.change_query(|query| *query = unfiltered, cx);
        // Le bouton disparaît avec le message.
        self.table.focus_handle(cx).focus(window, cx);
    }

    fn empty_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
    }

    fn go_to_first_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            if !table.delegate().shown().is_empty() {
                table.set_selected_row(0, cx);
                table.focus_handle(cx).focus(window, cx);
            }
        });
    }

    fn close_branches(&mut self, cx: &mut Context<Self>) {
        self.table
            .update(cx, |table, cx| table.delegate_mut().close_branches(cx));
    }

    /// `Espace` sur le tableau lui-même ; sur un de ses boutons, c'est le bouton qui répond.
    fn tick_row(&mut self, _: &TickRow, window: &mut Window, cx: &mut Context<Self>) {
        let table = self.table.read(cx);
        let line = table
            .selected_row()
            .filter(|_| table.focus_handle(cx).is_focused(window));
        let Some(repo) = line.and_then(|line| table.delegate().repo_at(line, cx)) else {
            return cx.propagate();
        };
        self.book.update(cx, |book, cx| {
            let is_ticked = book.row(&repo, cx).is_some_and(|row| row.is_ticked);
            book.tick(&[repo], !is_ticked, cx);
        });
    }

    fn has_table(&self, cx: &App) -> bool {
        let list = self.book.read(cx).list();
        list.is_some_and(|list| !list.repos.is_empty())
    }

    /// Le clavier ne se perd pas : quand ce qui l'avait disparaît, il va au tableau, ou à ce panneau s'il
    /// n'y a pas de tableau.
    fn settle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_ours = if self.has_table(cx) {
            self.focus_handle.is_focused(window)
        } else {
            self.focus_handle.contains_focused(window, cx)
        };
        if is_ours {
            self.focus_handle(cx).focus(window, cx);
        }
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let book = self.book.read(cx);
        match (book.list(), book.list_failure()) {
            (Some(list), _) if !list.repos.is_empty() => self.render_list(cx),
            (_, Some(failure)) => {
                let failure = failure.clone();
                self.failure_page(&failure, cx).into_any_element()
            }
            (Some(_), None) => Page::new("No repository")
                .text(
                    "The GitHub App sees no repository in this organization. Add repositories to \
                     its installation on GitHub.",
                )
                .into_any_element(),
            (None, None) => self.patience.clone().into_any_element(),
        }
    }

    fn failure_page(&self, failure: &ApiFailure, cx: &mut Context<Self>) -> impl IntoElement {
        let authorize = authorize_button(failure);
        let again = self.try_again_button(cx);
        let again = if authorize.is_none() {
            again.primary()
        } else {
            again.outline()
        };
        Page::new(failure.heading()).text(failure.advice()).child(
            h_flex()
                .gap_2()
                .when_some(authorize, |buttons, button| buttons.child(button.primary()))
                .child(again),
        )
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let has_current = self.table.read(cx).selected_row().is_some();
        let table = DataTable::new(&self.table)
            .accessibility_label("Repositories")
            .bordered(false)
            .with_size(Size::Size(px(34.)))
            .header_row_height(px(28.))
            // La barre de la ligne courante dit déjà que le clavier est là.
            .focus_ring(!has_current);
        v_flex()
            .size_full()
            .child(self.render_toolbar(cx))
            .children(self.render_notice(cx))
            .child(div().flex_1().min_h_0().text_size(ROW_TEXT).child(table))
            .child(self.render_action_bar(cx))
            .into_any_element()
    }
}

impl Render for Repositories {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = self.width;
        self.table.update(cx, |table, cx| {
            RepoTable::follow_window(table, width, window, cx);
        });
        div()
            .size_full()
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::tick_row))
            .child(self.render_content(cx))
    }
}
