//! Le tableau des dépôts : ses colonnes, les lignes qu'il montre, et la liste de branches ouverte.

use std::ops::Range;

use gpui_kit::{
    App, AppContext, Context, DismissEvent, Div, Edges, Entity, Focusable, InteractiveElement,
    IntoElement, ParentElement, Pixels, Stateful, StyleRefinement, Styled, Subscription,
    WeakEntity, Window,
    component::{
        ActiveTheme, SelectionKey,
        button::Button,
        checkbox::Checkbox,
        h_flex,
        label::Label,
        popover::Popover,
        table::{Column, TableDelegate, TableState},
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px,
};

use super::{
    Repositories,
    book::RepoBook,
    branch_list::BranchList,
    cells::{BUTTON_SIDE, Cell, RowCells},
};
use crate::{
    run_plan::{CheckState, RepoKey},
    screens::{
        elements::Page,
        look::{SMALL_TEXT, ticked_row},
    },
};

pub type Table = TableState<RepoTable>;

/// Chaque colonne, son titre, et sa part de la largeur que la case laisse.
const COLUMNS: [(Cell, &str, f32); 5] = [
    (Cell::Tick, "Select", 0.),
    (Cell::Repo, "Repository", 0.316),
    (Cell::Branch, "Branch", 0.218),
    (Cell::Pipeline, "Pipeline", 0.190),
    (Cell::LastRun, "Last run", 0.276),
];
const TICK_WIDTH: Pixels = px(40.);
/// Les cases s'alignent sur le titre de la page. gpui-kit ajoute une marge à droite des titres de colonne,
/// et pas des cases d'une ligne : centrées, elles ne tomberaient pas sous la leur.
const TICK_LEFT: Pixels = px(14.);
/// Laissé libre à droite : la barre de défilement flotte au-dessus des lignes.
const SCROLLBAR_WIDTH: Pixels = px(14.);

struct OpenBranches {
    repo: RepoKey,
    list: Entity<BranchList>,
    /// `false` : une branche vient d'être choisie. La liste vit encore un instant, car c'est elle qui a le
    /// clavier, et gpui-kit ne le rend à qui l'avait que si celui qui l'a existe encore.
    is_open: bool,
    #[expect(dead_code, reason = "la détruire n'écouterait plus la liste")]
    picking: Subscription,
}

pub struct RepoTable {
    book: Entity<RepoBook>,
    owner: WeakEntity<Repositories>,
    /// La place, dans la liste du carnet, de chaque ligne à montrer.
    shown: Vec<usize>,
    width: Pixels,
    /// La ligne courante, celle que le clavier déplace.
    current: Option<usize>,
    /// Le tableau a le clavier, et la personne s'en sert.
    is_under_keyboard: bool,
    branches: Option<OpenBranches>,
}

impl RepoTable {
    pub fn open(
        book: Entity<RepoBook>,
        owner: WeakEntity<Repositories>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Table> {
        let delegate = Self {
            book,
            owner,
            shown: Vec::new(),
            width: px(0.),
            current: None,
            is_under_keyboard: false,
            branches: None,
        };
        cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .col_movable(false)
                .col_resizable(false)
                .col_selectable(false)
                .sortable(false)
        })
    }

    /// La même liste, relue : les lignes à l'écran ne bougent pas.
    pub fn renew(table: &mut Table, shown: Vec<usize>, cx: &mut Context<Table>) {
        let on_screen = table.visible_range().rows().clone();
        Self::replace(table, shown, on_screen, cx);
    }

    /// D'autres lignes : on repart du haut.
    pub fn start_over(table: &mut Table, shown: Vec<usize>, cx: &mut Context<Table>) {
        let height = table.visible_range().rows().len();
        table.scroll_to_row(0, cx);
        Self::replace(table, shown, 0..height, cx);
    }

    /// gpui-kit ne signale les lignes à l'écran que si leurs numéros changent, pas ce qu'elles montrent.
    fn replace(
        table: &mut Table,
        shown: Vec<usize>,
        on_screen: Range<usize>,
        cx: &mut Context<Table>,
    ) {
        let delegate = table.delegate_mut();
        delegate.shown = shown;
        delegate.tell_book(on_screen, cx);
        table.refresh(cx);
    }

    /// À chaque image, avant que le tableau ne se dessine.
    pub fn follow_window(
        table: &mut Table,
        width: Pixels,
        window: &Window,
        cx: &mut Context<Table>,
    ) {
        let is_focused = table.focus_handle(cx).is_focused(window);
        let current = table.selected_row();
        let delegate = table.delegate_mut();
        delegate.current = current;
        delegate.is_under_keyboard = is_focused && window.last_input_was_keyboard();
        if delegate.width != width {
            delegate.width = width;
            table.refresh(cx);
        }
    }

    pub fn shown(&self) -> &[usize] {
        &self.shown
    }

    pub fn repo_at(&self, line: usize, cx: &App) -> Option<RepoKey> {
        let list = self.book.read(cx).list()?;
        let repo = list.repos.get(*self.shown.get(line)?)?;
        Some(RepoKey::of(repo))
    }

    fn repos(&self, lines: Range<usize>, cx: &App) -> Vec<RepoKey> {
        let end = lines.end.min(self.shown.len());
        let lines = lines.start.min(end)..end;
        lines.filter_map(|line| self.repo_at(line, cx)).collect()
    }

    fn tell_book(&self, on_screen: Range<usize>, cx: &mut App) {
        let repos = self.repos(on_screen, cx);
        self.book.update(cx, |book, cx| book.show(repos, cx));
    }

    fn cells<'a>(&'a self, line: usize, cx: &'a App) -> Option<RowCells<'a>> {
        let row = self.book.read(cx).row_at(*self.shown.get(line)?, cx)?;
        Some(RowCells {
            row,
            book: &self.book,
            is_current: self.current == Some(line),
            cx,
        })
    }

    fn open_branches(&mut self, repo: RepoKey, window: &mut Window, cx: &mut Context<Table>) {
        let book = self.book.clone();
        let list = cx.new(|cx| BranchList::open(book, repo.clone(), window, cx));
        let picking = cx.subscribe(&list, |table, _, _: &DismissEvent, cx| {
            if let Some(branches) = &mut table.delegate_mut().branches {
                branches.is_open = false;
            }
            cx.notify();
        });
        self.branches = Some(OpenBranches {
            repo,
            list,
            is_open: true,
            picking,
        });
        cx.notify();
    }

    pub fn close_branches(&mut self, cx: &mut Context<Table>) {
        self.branches = None;
        cx.notify();
    }

    fn render_branch(&self, cells: &RowCells<'_>, table: WeakEntity<Table>) -> impl IntoElement {
        let repo = cells.row.key();
        let open = self.branches.as_ref().filter(|open| open.repo == repo);
        let list = open.map(|open| open.list.clone());
        let popover = Popover::new(("branches", cells.row.repo.id))
            .p_0()
            .open(open.is_some_and(|open| open.is_open))
            .on_open_change(move |is_open, window, cx| {
                // Une erreur ici : la fenêtre se ferme.
                let _ = table.update(cx, |table, cx| {
                    let delegate = table.delegate_mut();
                    if *is_open {
                        delegate.open_branches(repo.clone(), window, cx);
                    } else {
                        delegate.close_branches(cx);
                    }
                });
            })
            .trigger_style(StyleRefinement::default().w_full())
            .trigger(cells.branch_button())
            .when_some(list, |popover, list| {
                popover.content(move |_, _, _| list.clone())
            });
        div().mx(-BUTTON_SIDE).child(popover)
    }
}

impl TableDelegate for RepoTable {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.shown.len()
    }

    fn column(&self, place: usize, _: &App) -> Column {
        let (cell, title, share) = COLUMNS[place];
        let free = (self.width - TICK_WIDTH - SCROLLBAR_WIDTH).max(px(0.));
        let (width, left, right) = match cell {
            Cell::Tick => (TICK_WIDTH, TICK_LEFT, px(0.)),
            _ => ((free * share).floor(), px(8.), px(8.)),
        };
        Column::new(title, title)
            .width(width)
            .selectable(false)
            .paddings(Edges {
                top: px(0.),
                right,
                bottom: px(0.),
                left,
            })
    }

    fn row_key(&self, line: usize, cx: &App) -> Option<SelectionKey> {
        let list = self.book.read(cx).list()?;
        let repo = list.repos.get(*self.shown.get(line)?)?;
        Some(SelectionKey::from(repo.id))
    }

    fn cell_label(&self, line: usize, column: usize, cx: &App) -> Option<gpui_kit::SharedString> {
        let (cell, ..) = COLUMNS[column];
        self.cells(line, cx)?.name_of(cell).map(Into::into)
    }

    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        cx: &mut Context<Table>,
    ) -> impl IntoElement {
        let (cell, title, _) = COLUMNS[column];
        if cell != Cell::Tick {
            return Label::new(title)
                .text_size(SMALL_TEXT)
                .text_color(cx.theme().table_head_foreground)
                .into_any_element();
        }
        let state = {
            let repos = self.repos(0..self.shown.len(), cx);
            self.book.read(cx).state_of(&repos)
        };
        Checkbox::new("tick-all")
            .accessibility_label("Select all the repositories shown")
            .checked(state == CheckState::All)
            .indeterminate(state == CheckState::Some)
            .size_full()
            .items_center()
            .on_change(cx.listener(|table, is_ticked: &bool, _, cx| {
                let delegate = table.delegate();
                let repos = delegate.repos(0..delegate.shown.len(), cx);
                let book = delegate.book.clone();
                book.update(cx, |book, cx| book.tick(&repos, *is_ticked, cx));
            }))
            .into_any_element()
    }

    /// Ce qui s'ajoute ici se dessine sous les cases et par-dessus le fond que gpui-kit donne à la ligne
    /// courante : les deux se voient ensemble.
    fn render_tr(&mut self, line: usize, _: &mut Window, cx: &mut Context<Table>) -> Stateful<Div> {
        let cells = self.cells(line, cx);
        let is_ticked = cells.is_some_and(|cells| cells.row.is_ticked);
        let has_bar = self.is_under_keyboard && self.current == Some(line);
        let theme = cx.theme();
        div()
            .id(("row", line))
            .when(is_ticked, |row| {
                row.child(div().absolute().inset_0().bg(ticked_row(theme)))
            })
            .when(has_bar, |row| {
                let bar = div().absolute().left_0().top_0().bottom_0();
                row.child(bar.w(px(2.)).bg(theme.ring))
            })
    }

    fn render_td(
        &mut self,
        line: usize,
        column: usize,
        _: &mut Window,
        cx: &mut Context<Table>,
    ) -> impl IntoElement {
        let table = cx.weak_entity();
        let place = v_flex().size_full().justify_center();
        let Some(cells) = self.cells(line, cx) else {
            return place;
        };
        let (cell, ..) = COLUMNS[column];
        match cell {
            Cell::Tick => place.child(cells.tick()),
            Cell::Repo => place.child(cells.repo()),
            Cell::Branch => place.child(self.render_branch(&cells, table)),
            Cell::Pipeline => place.child(cells.pipeline()),
            Cell::LastRun => place.child(cells.last_run()),
        }
    }

    fn render_last_empty_col(
        &mut self,
        _: &mut Window,
        _: &mut Context<Table>,
    ) -> impl IntoElement {
        div()
    }

    fn render_empty(&mut self, _: &mut Window, _: &mut Context<Table>) -> impl IntoElement {
        let owner = self.owner.clone();
        let clear = Button::new("clear-filters")
            .label("Clear the filters")
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| view.clear_filters(window, cx));
            });
        Page::new("No repository matches these filters")
            .text("Change the search or the filters to see more repositories.")
            .child(h_flex().child(clear))
    }

    /// Appelé pendant le dessin.
    fn visible_rows_changed(
        &mut self,
        on_screen: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Table>,
    ) {
        self.tell_book(on_screen.clone(), cx);
        let repos = self.repos(on_screen, cx);
        let is_gone = |open: &OpenBranches| !repos.contains(&open.repo);
        let Some(gone) = self.branches.take_if(|open| is_gone(open)) else {
            return;
        };
        // Sa ligne n'est plus dessinée : gpui-kit ne rendra pas le clavier à sa place.
        if gone.list.focus_handle(cx).contains_focused(window, cx) {
            cx.defer_in(window, |table, window, cx| {
                table.focus_handle(cx).focus(window, cx);
            });
        }
    }
}
