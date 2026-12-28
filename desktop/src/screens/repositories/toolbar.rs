//! Au-dessus du tableau : la recherche, les filtres et le tri, puis ce qu'il faut savoir de la liste.

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Focusable, IntoElement, ParentElement, Pixels, Styled,
    WeakEntity, Window,
    component::{
        ActiveTheme, Disableable, Selectable, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::Input,
        label::Label,
        menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder,
    px,
};

use super::{
    Repositories,
    query::{RepoQuery, RepoSort, languages_of},
};
use crate::{
    screens::{
        elements::web_page,
        look::{ROW_TEXT, SMALL_TEXT, icon},
    },
    server_api::ApiFailure,
    server_types::RepoVisibility,
};

/// En dessous, le tri n'a plus que son dessin.
const ROOM_FOR_WORDS: Pixels = px(620.);

const VISIBILITIES: [(RepoVisibility, &str); 3] = [
    (RepoVisibility::Private, "Private"),
    (RepoVisibility::Public, "Public"),
    (RepoVisibility::Internal, "Internal"),
];
const SORTS: [(RepoSort, &str); 2] = [(RepoSort::Pushed, "Last push"), (RepoSort::Name, "Name")];

impl Repositories {
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let quiet = cx.theme().muted_foreground;
        let search = Input::new(&self.search)
            .id("search")
            .aria_label("Find a repository")
            .prefix(icon("search").size(px(14.)).text_color(quiet))
            .cleanable(true)
            .small()
            .text_size(ROW_TEXT)
            .w(px(240.))
            .min_w(px(96.))
            .flex_shrink_1();
        let is_updating = self.book.read(cx).is_updating();
        let refresh = Button::new("refresh")
            .ghost()
            .small()
            .icon(icon("refresh-cw"))
            .tooltip("Refresh (F5)")
            .accessibility_label("Refresh")
            .disabled(is_updating)
            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx)));
        h_flex()
            .flex_none()
            .h(px(44.))
            .pl(px(14.))
            .pr(px(10.))
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(Label::new("Repositories").flex_none().font_semibold())
            .child(Label::new(self.count(cx)).flex_none().text_color(quiet))
            .child(div().flex_1())
            .child(search)
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .child(self.filters_button(cx))
                    .child(self.sort_button(cx))
                    .child(refresh),
            )
    }

    /// Les archivés ne comptent que si on les montre.
    fn count(&self, cx: &App) -> String {
        let list = self.book.read(cx).list();
        let repos = list.map_or(&[][..], |list| &list.repos);
        let is_counted = |repo: &&_| self.query.counts(repo);
        let total = repos.iter().filter(is_counted).count();
        let shown = self.table.read(cx).delegate().shown().len();
        if shown == total {
            total.to_string()
        } else {
            format!("{shown} of {total}")
        }
    }

    fn filters_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let label = match self.query.filters_count() {
            0 => "Filters".to_owned(),
            1 => "1 filter".to_owned(),
            count => format!("{count} filters"),
        };
        let view = cx.weak_entity();
        Button::new("filters")
            .ghost()
            .small()
            .icon(icon("list-filter"))
            .label(label)
            .text_size(ROW_TEXT)
            .selected(self.query.filters_count() > 0)
            .dropdown_menu(move |menu, window, cx| filters_menu(menu, &view, window, cx))
    }

    fn sort_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.query.sort;
        let name = SORTS.iter().find(|(sort, _)| *sort == current);
        let name = name.map_or("", |(_, name)| name);
        let view = cx.weak_entity();
        Button::new("sort")
            .ghost()
            .small()
            .icon(icon("arrow-down-wide-narrow"))
            .when(self.width >= ROOM_FOR_WORDS, |button| button.label(name))
            .text_size(ROW_TEXT)
            .accessibility_label(format!("Sort: {name}"))
            .tooltip("Sort")
            .dropdown_menu(move |menu, _, _| {
                SORTS.into_iter().fold(menu, |menu, (sort, name)| {
                    let item = PopupMenuItem::new(name).checked(sort == current);
                    menu.item(item.on_click(changing(&view, move |query| query.sort = sort)))
                })
            })
    }

    /// Ce qu'il faut savoir avant de se fier à la liste : elle date, ou il en manque.
    pub(super) fn render_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let book = self.book.read(cx);
        let line = h_flex()
            .flex_none()
            .min_h(px(36.))
            .px(px(14.))
            .py_1()
            .gap_2()
            .text_size(ROW_TEXT)
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted);
        if let Some(failure) = book.list_failure() {
            let is_updating = book.is_updating();
            let mark = icon("triangle-alert")
                .flex_none()
                .size(px(14.))
                .text_color(cx.theme().warning);
            let advice = Label::new(failure.advice()).text_color(cx.theme().muted_foreground);
            let words = h_flex()
                .flex_1()
                .min_w_0()
                .flex_wrap()
                .gap_x_2()
                .child(Label::new(failure.heading()).font_medium())
                .child(advice);
            let line = line
                .child(mark)
                .child(words)
                .when_some(authorize_button(failure), |line, button| {
                    line.child(button.small())
                })
                .child(self.try_again_button(cx).small().disabled(is_updating));
            return Some(line.into_any_element());
        }
        let list = book.list().filter(|list| list.truncated)?;
        let text = format!(
            "Showing the first {} of {} repositories",
            list.repos.len(),
            list.total_count
        );
        let line = line.text_size(SMALL_TEXT).child(Label::new(text));
        Some(line.into_any_element())
    }

    pub(super) fn try_again_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("try-again")
            .label("Try again")
            .on_click(cx.listener(|this, _, window, cx| {
                // Le bouton va disparaître.
                this.focus_handle(cx).focus(window, cx);
                this.refresh(cx);
            }))
    }
}

/// GitHub attend que la personne autorise l'application pour l'authentification unique de l'organisation.
pub(super) fn authorize_button(failure: &ApiFailure) -> Option<Button> {
    let ApiFailure::Refused(refusal) = failure else {
        return None;
    };
    let page = refusal.sso_url.as_deref().and_then(web_page)?;
    let button = Button::new("authorize").label("Authorize on GitHub");
    Some(button.on_click(move |_, _, cx| cx.open_url(&page)))
}

/// Ce qu'une ligne de menu change à la recherche.
fn changing(
    view: &WeakEntity<Repositories>,
    change: impl Fn(&mut RepoQuery) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let view = view.clone();
    move |_, _, cx| {
        // Une erreur ici : la fenêtre se ferme.
        let _ = view.update(cx, |view, cx| view.change_query(&change, cx));
    }
}

/// Construit à chaque ouverture. Choisir de nouveau ce qui est coché l'enlève.
fn filters_menu(
    menu: PopupMenu,
    view: &WeakEntity<Repositories>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(shared) = view.upgrade() else {
        return menu;
    };
    let this = shared.read(cx);
    let query = this.query.clone();
    let list = this.book.read(cx).list();
    let languages = list.map_or_else(Vec::new, |list| languages_of(&list.repos));
    let menu =
        VISIBILITIES
            .into_iter()
            .fold(menu.label("Visibility"), |menu, (visibility, name)| {
                let is_set = query.visibility == Some(visibility);
                let wanted = (!is_set).then_some(visibility);
                let item = PopupMenuItem::new(name).checked(is_set);
                menu.item(item.on_click(changing(view, move |query| query.visibility = wanted)))
            });
    let archived = PopupMenuItem::new("Show archived")
        .checked(query.shows_archived)
        .on_click(changing(view, |query| {
            query.shows_archived = !query.shows_archived;
        }));
    let menu = menu.separator();
    let menu = if languages.is_empty() {
        menu
    } else {
        let (view, current) = (view.clone(), query.language);
        menu.submenu("Language", window, cx, move |menu, _, _| {
            languages_menu(menu, &languages, current.as_deref(), &view)
        })
    };
    menu.item(archived)
}

fn languages_menu(
    menu: PopupMenu,
    languages: &[String],
    current: Option<&str>,
    view: &WeakEntity<Repositories>,
) -> PopupMenu {
    let menu = menu.max_h(px(320.)).scrollable(true);
    languages.iter().fold(menu, |menu, language| {
        let is_set = current == Some(language.as_str());
        let wanted = (!is_set).then(|| language.clone());
        let item = PopupMenuItem::new(language.clone()).checked(is_set);
        menu.item(item.on_click(changing(view, move |query| {
            query.language = wanted.clone();
        })))
    })
}
