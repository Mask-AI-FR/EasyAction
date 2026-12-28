//! Le dessin d'une ligne, case par case, et ce qu'un lecteur d'écran en dit.

use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, ParentElement, Pixels, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    component::{
        ActiveTheme, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        label::Label,
        menu::DropdownMenu,
        tooltip::Tooltip,
    },
    div,
    prelude::FluentBuilder,
    px,
};

use super::{
    book::RepoBook,
    pipeline_menu::pipeline_items,
    row::{LastRun, RowView, failure_reason},
};
use crate::{
    run_plan::Pipeline,
    run_tracker::{Signal, now},
    screens::{
        elements::{ago, signal_mark, web_page},
        look::{ROW_TEXT, SMALL_TEXT, icon},
    },
    server_types::RepoVisibility,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Tick,
    Repo,
    Branch,
    Pipeline,
    LastRun,
}

/// Ce qu'un bouton sans bord ajoute de chaque côté de son texte : retiré, le texte s'aligne sur le titre
/// de la colonne.
pub const BUTTON_SIDE: Pixels = px(7.);

/// Une ligne, et de quoi la dessiner.
pub struct RowCells<'a> {
    pub row: RowView<'a>,
    pub book: &'a Entity<RepoBook>,
    /// `Tab` ne passe que par les contrôles de la ligne courante : par ceux de toutes les lignes, il
    /// n'arriverait jamais au bouton qui lance.
    pub is_current: bool,
    pub cx: &'a App,
}

impl RowCells<'_> {
    pub fn name_of(&self, cell: Cell) -> Option<String> {
        match cell {
            Cell::Tick => self.row.is_ticked.then(|| "Selected".to_owned()),
            Cell::Repo => Some(self.repo_words()),
            Cell::Branch => Some(self.row.branch.to_owned()),
            Cell::Pipeline => Some(self.pipeline_words().to_owned()),
            Cell::LastRun => self.row.last_run().map(|last| self.run_words(&last)),
        }
    }

    fn repo_words(&self) -> String {
        let repo = self.row.repo;
        let visibility = match repo.visibility {
            RepoVisibility::Public => ", public",
            RepoVisibility::Private => ", private",
            RepoVisibility::Internal => ", internal",
            RepoVisibility::Unrecognized => "",
        };
        let archived = if repo.archived { ", archived" } else { "" };
        format!("{}{visibility}{archived}", repo.name)
    }

    fn pipeline_words(&self) -> &str {
        if self.row.pipelines.is_none() {
            return "Loading";
        }
        match self.row.pipeline() {
            None => "Unavailable",
            Some(Pipeline::Chosen(workflow)) => &workflow.name,
            Some(Pipeline::ToChoose) => "Choose a pipeline",
            Some(Pipeline::Nothing) => "No pipeline",
        }
    }

    fn run_words(&self, last: &LastRun) -> String {
        let state = last.state.label;
        match self.age_of(last) {
            Some(age) => format!("{state} {age}"),
            None => state.to_owned(),
        }
    }

    fn age_of(&self, last: &LastRun) -> Option<String> {
        Some(ago(last.started_at()?, now(self.cx)))
    }

    fn id(&self, part: &'static str) -> (&'static str, u64) {
        (part, self.row.repo.id)
    }

    fn quiet(&self, text: impl Into<SharedString>) -> Label {
        words(text).text_color(self.cx.theme().muted_foreground)
    }

    /// Un bouton sans bord, large comme sa case, dont le texte est aligné sur le titre de la colonne.
    fn wide_button(&self, part: &'static str, text: Label) -> Button {
        let caret = icon("chevron-down")
            .flex_none()
            .size(px(12.))
            .text_color(self.cx.theme().muted_foreground);
        Button::new(self.id(part))
            .ghost()
            .small()
            .w_full()
            .min_w_0()
            .tab_stop(self.is_current)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .child(text.truncate())
                    .child(caret),
            )
    }

    pub fn tick(&self) -> AnyElement {
        let (book, repo) = (self.book.downgrade(), self.row.key());
        Checkbox::new(self.id("tick"))
            .accessibility_label(format!("Select {}", self.row.repo.name))
            .checked(self.row.is_ticked)
            .tab_stop(self.is_current)
            .size_full()
            .items_center()
            .on_change(move |is_ticked, _, cx| {
                // Une erreur ici : la fenêtre se ferme.
                let _ = book.update(cx, |book, cx| {
                    book.tick(std::slice::from_ref(&repo), *is_ticked, cx);
                });
            })
            .into_any_element()
    }

    pub fn repo(&self) -> AnyElement {
        let repo = self.row.repo;
        let quiet = self.cx.theme().muted_foreground;
        let mark = |drawing: &str, tip: &'static str| {
            div()
                .id(drawing.to_owned())
                .flex_none()
                .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
                .child(icon(drawing).size(px(12.)).text_color(quiet))
        };
        h_flex()
            .min_w_0()
            .gap_1p5()
            .child(self.repo_name())
            .when(repo.visibility == RepoVisibility::Private, |cell| {
                cell.child(mark("lock", "Private"))
            })
            .when(repo.visibility == RepoVisibility::Internal, |cell| {
                cell.child(mark("building-2", "Internal"))
            })
            .when(repo.archived, |cell| {
                cell.child(self.quiet("Archived").flex_none().text_size(SMALL_TEXT))
            })
            .into_any_element()
    }

    fn repo_name(&self) -> AnyElement {
        let repo = self.row.repo;
        let name = words(repo.name.clone()).font_medium().truncate();
        let Some(page) = web_page(&repo.html_url) else {
            return name.min_w_0().into_any_element();
        };
        let tip = match &repo.description {
            Some(description) => format!("{}: {description}", repo.full_name),
            None => repo.full_name.clone(),
        };
        let group = "repo-name";
        Button::new(self.id("repo"))
            .text()
            .group(group)
            .flex_shrink_1()
            .min_w_0()
            .tab_stop(self.is_current)
            .accessibility_label(format!("Open {} on GitHub", repo.name))
            .tooltip(tip)
            .on_click(move |_, _, cx| cx.open_url(&page))
            .child(
                div()
                    .min_w_0()
                    .group_hover(group, |name| name.text_decoration_1())
                    .child(name),
            )
            .into_any_element()
    }

    /// Le bouton seul : c'est le tableau qui ouvre la liste.
    pub fn branch_button(&self) -> Button {
        let theme = self.cx.theme();
        let branch = self.row.branch.to_owned();
        let color = if self.row.is_on_default_branch() {
            theme.muted_foreground
        } else {
            theme.foreground
        };
        let text = Label::new(branch.clone())
            .font_family(theme.mono_font_family.clone())
            .text_size(SMALL_TEXT)
            .text_color(color);
        self.wide_button("branch", text)
            .accessibility_label(format!("Branch of {}: {branch}", self.row.repo.name))
            .tooltip(branch)
    }

    pub fn pipeline(&self) -> AnyElement {
        if self.row.pipelines.is_none() {
            return self.awaited(px(64.));
        }
        let pipeline = self.pipeline_words().to_owned();
        let chosen = match self.row.pipeline() {
            Some(Pipeline::Chosen(workflow)) => Some(workflow),
            _ => None,
        };
        let text = match chosen {
            Some(_) => words(pipeline.clone()),
            None => self.quiet(pipeline.clone()),
        };
        if self.row.has_choice() {
            let name = format!("Pipeline of {}: {pipeline}", self.row.repo.name);
            return self.pipeline_menu(text, name);
        }
        let path = chosen.map(|workflow| SharedString::from(workflow.path.clone()));
        div()
            .id(self.id("pipeline"))
            .test_support()
            .min_w_0()
            .when_some(path, |cell, path| {
                cell.tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
            })
            .child(text.truncate())
            .into_any_element()
    }

    fn pipeline_menu(&self, text: Label, name: String) -> AnyElement {
        let (book, repo) = (self.book.downgrade(), self.row.key());
        let menu = self
            .wide_button("pipeline", text)
            .accessibility_label(name)
            .dropdown_menu(move |menu, _, cx| {
                let Some(shared) = book.upgrade() else {
                    return menu;
                };
                let Some(row) = shared.read(cx).row(&repo, cx) else {
                    return menu;
                };
                let items = pipeline_items(&row, &repo, &shared);
                items.into_iter().fold(menu, |menu, item| menu.item(item))
            });
        div().mx(-BUTTON_SIDE).child(menu).into_any_element()
    }

    pub fn last_run(&self) -> AnyElement {
        if let Some(Err(failure)) = self.row.pipelines {
            let reason = failure_reason(failure);
            let (book, repo) = (self.book.downgrade(), self.row.key());
            let again = Button::new(self.id("retry"))
                .link()
                .tab_stop(self.is_current)
                .accessibility_label(format!("{reason}. Read {} again", repo.name))
                .tooltip(reason)
                .on_click(move |_, _, cx| {
                    let _ = book.update(cx, |book, cx| book.retry(&repo, cx));
                })
                .child(words("Try again"));
            return h_flex().child(again).into_any_element();
        }
        match self.row.last_run() {
            Some(last) => self.run(&last),
            None if self.row.pipelines.is_none() => self.awaited(px(88.)),
            None => div().into_any_element(),
        }
    }

    fn run(&self, last: &LastRun) -> AnyElement {
        let state = last.state;
        let color = match state.signal {
            Signal::Failed => self.cx.theme().danger,
            Signal::Never => self.cx.theme().muted_foreground,
            _ => self.cx.theme().foreground,
        };
        // Dite aux deux textes : chacun avec la sienne, l'un des deux tomberait un point plus haut.
        let height = px(18.);
        let word = words(state.label).text_color(color).line_height(height);
        let state = h_flex()
            .max_w_full()
            .gap_1p5()
            .child(signal_mark(state.signal, self.cx))
            .child(word.truncate());
        // L'âge passe à une deuxième ligne, qu'on ne voit pas, quand la case est trop étroite pour les
        // deux : le mot seul dit l'essentiel.
        let line = h_flex()
            .w_full()
            .h(height)
            .flex_wrap()
            .overflow_hidden()
            .gap_x_1p5()
            .child(state)
            .when_some(self.age_of(last), |line, age| {
                line.child(self.quiet(age).flex_none().line_height(height))
            });
        let Some(page) = last.page.and_then(web_page) else {
            return line.into_any_element();
        };
        Button::new(self.id("run"))
            .text()
            .w_full()
            .min_w_0()
            .tab_stop(self.is_current)
            .accessibility_label(format!("{}. Open on GitHub", self.run_words(last)))
            .when_some(last.started_at(), |button, started| {
                button.tooltip(started.strftime("Started %Y-%m-%d %H:%M UTC").to_string())
            })
            .on_click(move |_, _, cx| cx.open_url(&page))
            .child(line)
            .into_any_element()
    }

    /// La place d'un texte qu'on attend. Rien n'y bouge : une ligne arrive en une seconde, et vingt lignes
    /// qui s'animent fatiguent.
    fn awaited(&self, width: Pixels) -> AnyElement {
        div()
            .w(width)
            .max_w_full()
            .h(px(8.))
            .rounded_full()
            .bg(self.cx.theme().muted)
            .into_any_element()
    }
}

/// Un texte de la ligne. Sa taille est dite ici : un bouton imposerait la sienne.
fn words(text: impl Into<SharedString>) -> Label {
    Label::new(text).text_size(ROW_TEXT)
}
