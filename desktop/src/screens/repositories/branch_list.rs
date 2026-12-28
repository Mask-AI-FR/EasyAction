//! Les branches d'un dépôt : on tape pour chercher, `Entrée` choisit.

use gpui_kit::{
    AnyElement, App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Render, Styled, Task, Window,
    component::{
        ActiveTheme, IndexPath, Sizable,
        button::Button,
        h_flex,
        label::Label,
        list::{List, ListDelegate, ListEvent, ListItem, ListState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use jiff::Timestamp;

use super::{book::RepoBook, row::failure_reason};
use crate::{
    run_plan::RepoKey,
    run_tracker::now,
    screens::{
        elements::{Patience, ago},
        look::{ROW_TEXT, SMALL_TEXT, icon},
    },
    server_types::{BranchSummary, BranchesBody},
};

pub struct BranchList {
    book: Entity<RepoBook>,
    repo: RepoKey,
    patience: Entity<Patience>,
    /// Une fois montrée, elle ne change plus sous le pointeur.
    branches: Option<Entity<ListState<Branches>>>,
    focus_handle: FocusHandle,
}

/// La personne a choisi.
impl EventEmitter<DismissEvent> for BranchList {}

impl Focusable for BranchList {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BranchList {
    /// Prend le clavier, puis le donne à la recherche dès que les branches arrivent.
    pub fn open(
        book: Entity<RepoBook>,
        repo: RepoKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_in(&book, window, |this, _, window, cx| this.follow(window, cx))
            .detach();
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        book.update(cx, |book, cx| book.read_branches(&repo, cx));
        let mut this = Self {
            book,
            repo,
            patience: cx.new(Patience::new),
            branches: None,
            focus_handle,
        };
        this.follow(window, cx);
        this
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let book = self.book.read(cx);
        let Some(Ok(body)) = book
            .branches(&self.repo)
            .filter(|_| self.branches.is_none())
        else {
            return;
        };
        let Some(row) = book.row(&self.repo, cx) else {
            return;
        };
        let branches = Branches::new(body, row.branch);
        let current = branches.place_of_current();
        let list = cx.new(|cx| {
            let mut list = ListState::new(branches, window, cx).searchable(true);
            list.set_selected_index(current, window, cx);
            list.scroll_to_selected_item(window, cx);
            list
        });
        cx.subscribe_in(&list, window, Self::on_list).detach();
        if self.focus_handle.contains_focused(window, cx) {
            list.update(cx, |list, cx| list.focus(window, cx));
        }
        self.branches = Some(list);
    }

    fn on_list(
        &mut self,
        list: &Entity<ListState<Branches>>,
        event: &ListEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ListEvent::Confirm(place) = event else {
            return;
        };
        let branch = list.read(cx).delegate().branch_at(*place);
        if let Some(branch) = branch.map(|branch| branch.name.clone()) {
            self.book.update(cx, |book, cx| {
                book.pick_branch(&self.repo, &branch, cx);
            });
            cx.emit(DismissEvent);
        }
    }

    fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Le bouton va disparaître.
        self.focus_handle.focus(window, cx);
        self.patience = cx.new(Patience::new);
        self.book
            .update(cx, |book, cx| book.read_branches(&self.repo, cx));
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(branches) = &self.branches {
            return List::new(branches)
                .search_placeholder("Find a branch")
                .max_h(px(280.))
                .p_1()
                .into_any_element();
        }
        let Some(Err(failure)) = self.book.read(cx).branches(&self.repo) else {
            return div()
                .h(px(120.))
                .child(self.patience.clone())
                .into_any_element();
        };
        let reason = Label::new(failure_reason(failure)).text_color(cx.theme().muted_foreground);
        let again = Button::new("read-branches-again")
            .small()
            .label("Try again")
            .on_click(cx.listener(|this, _, window, cx| this.read_again(window, cx)));
        v_flex()
            .p_3()
            .gap_1()
            .text_size(ROW_TEXT)
            .child(Label::new("Branches unavailable"))
            .child(reason)
            .child(h_flex().pt_2().child(again))
            .into_any_element()
    }

    /// Le serveur ne rend que les plus récentes d'un très grand dépôt.
    fn cut_notice(&self, cx: &App) -> Option<Label> {
        let count = self.branches.as_ref()?.read(cx).delegate().cut_at?;
        Some(Label::new(format!("Only the {count} most recent branches")))
    }
}

impl Render for BranchList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        v_flex()
            .id("branch-list")
            .track_focus(&self.focus_handle)
            .w(px(300.))
            .child(self.render_content(cx))
            .when_some(self.cut_notice(cx), |list, notice| {
                let notice = notice
                    .text_size(SMALL_TEXT)
                    .text_color(cx.theme().muted_foreground);
                list.child(
                    div()
                        .px_3()
                        .py_2()
                        .border_t_1()
                        .border_color(border)
                        .child(notice),
                )
            })
    }
}

struct Branch {
    name: String,
    /// `None` : GitHub ne l'a pas dit, ou elle n'est plus dans sa liste.
    committed_at: Option<Timestamp>,
    is_default: bool,
}

impl Branch {
    fn of(summary: &BranchSummary, default_branch: &str) -> Self {
        let committed_at = summary.committed_at.as_deref();
        Self {
            name: summary.name.clone(),
            committed_at: committed_at.and_then(|date| date.parse().ok()),
            is_default: summary.name == default_branch,
        }
    }
}

struct Branches {
    /// Dans l'ordre du serveur : celle par défaut, puis les plus récentes.
    all: Vec<Branch>,
    /// La place, dans `all`, de celles qui correspondent à la recherche.
    found: Vec<usize>,
    /// Celle de la ligne.
    current: String,
    /// Combien le serveur en a rendu, s'il y en a d'autres.
    cut_at: Option<usize>,
}

impl Branches {
    /// Une branche choisie que GitHub ne liste plus reste en tête : on la voit, et on peut la quitter.
    fn new(body: &BranchesBody, current: &str) -> Self {
        let listed = body.branches.iter();
        let mut all: Vec<_> = listed
            .map(|branch| Branch::of(branch, &body.default_branch))
            .collect();
        if all.iter().all(|branch| branch.name != current) {
            let unlisted = Branch {
                name: current.to_owned(),
                committed_at: None,
                is_default: current == body.default_branch,
            };
            all.insert(0, unlisted);
        }
        Self {
            found: (0..all.len()).collect(),
            all,
            current: current.to_owned(),
            cut_at: body.truncated.then_some(body.branches.len()),
        }
    }

    fn branch_at(&self, place: IndexPath) -> Option<&Branch> {
        self.all.get(*self.found.get(place.row)?)
    }

    fn place_of_current(&self) -> Option<IndexPath> {
        let place = self
            .all
            .iter()
            .position(|branch| branch.name == self.current);
        place.map(|row| IndexPath::default().row(row))
    }
}

impl ListDelegate for Branches {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.found.len()
    }

    fn perform_search(
        &mut self,
        search: &str,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        let needle = search.trim().to_lowercase();
        let matches = |place: &usize| self.all[*place].name.to_lowercase().contains(&needle);
        self.found = (0..self.all.len()).filter(matches).collect();
        Task::ready(())
    }

    /// La liste elle-même montre laquelle est sous la main.
    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        cx.notify();
    }

    fn item_accessibility_label(
        &self,
        place: IndexPath,
        _: &App,
    ) -> Option<gpui_kit::SharedString> {
        let branch = self.branch_at(place)?;
        let mark = if branch.is_default { " (default)" } else { "" };
        Some(format!("{}{mark}", branch.name).into())
    }

    fn render_item(
        &mut self,
        place: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let branch = self.branch_at(place)?;
        let quiet = cx.theme().muted_foreground;
        let name = Label::new(branch.name.clone())
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(SMALL_TEXT)
            .truncate();
        let detail = |text: String| {
            Label::new(text)
                .flex_none()
                .text_size(SMALL_TEXT)
                .text_color(quiet)
        };
        let age = branch.committed_at.map(|then| ago(then, now(cx)));
        let line = h_flex()
            .gap_2()
            .child(name)
            .when(branch.is_default, |line| {
                line.child(detail("default".to_owned()).id("default"))
            })
            .child(div().flex_1())
            .when_some(age, |line, age| line.child(detail(age).id("age")));
        let item = ListItem::new(place)
            .px_2()
            .rounded(cx.theme().radius)
            .check_icon(icon("check"))
            .confirmed(branch.name == self.current)
            .child(line);
        Some(item)
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div().p_3().child(
            Label::new("No branch matches")
                .text_size(ROW_TEXT)
                .text_color(cx.theme().muted_foreground),
        )
    }
}
