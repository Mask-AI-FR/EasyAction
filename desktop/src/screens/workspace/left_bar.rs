//! La barre de gauche : les organisations, les pages du site, puis la personne.

use std::rc::Rc;

use gpui_kit::{
    App, ClickEvent, Context, ElementId, Focusable, InteractiveElement, IntoElement, ParentElement,
    Pixels, Role, StatefulInteractiveElement, Styled, Window,
    component::{
        ActiveTheme, Collapsible, Disableable, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        h_flex,
        label::Label,
        sidebar::{Sidebar, SidebarItem, SidebarMenu, SidebarMenuItem},
        v_flex,
    },
    prelude::FluentBuilder,
    px,
};

use super::{Orgs, Workspace};
use crate::{
    screens::{
        elements::failure_text,
        look::{ROW_TEXT, SMALL_TEXT, icon},
        sign_out::SignOut,
    },
    server_types::AccountRole,
};

pub(super) const WIDTH: Pixels = px(208.);

impl Workspace {
    pub(super) fn render_left_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let orgs = self.listed_orgs().into_iter().map(|login| {
            SidebarMenuItem::new(login.clone())
                .id(login.clone())
                .text_size(ROW_TEXT)
                .active(self.current_org() == Some(login.as_str()))
                .on_click(cx.listener(move |this, _, _, cx| this.open_org(&login, cx)))
        });
        let mut orgs = Section::new("Organizations", orgs);
        if matches!(self.orgs, Orgs::Failed(_)) {
            let read_again = cx.listener(|this, _: &ClickEvent, window, cx| {
                // Le bouton va disparaître.
                this.focus_handle(cx).focus(window, cx);
                this.read_orgs(cx);
            });
            orgs.read_again = Some(Rc::new(read_again));
        }
        Sidebar::new("left-bar")
            .w(WIDTH)
            .child(orgs)
            .child(Section::new("On the website", self.website_pages()))
            .footer(self.render_account(cx))
    }

    /// Sans la liste, l'organisation ouverte la fois d'avant suffit pour travailler.
    fn listed_orgs(&self) -> Vec<String> {
        match &self.orgs {
            Orgs::Listed(body) => body.orgs.iter().map(|org| org.login.clone()).collect(),
            _ => self.current_org.iter().cloned().collect(),
        }
    }

    fn website_pages(&self) -> Vec<SidebarMenuItem> {
        let mut pages = Vec::new();
        if let Some(org) = self.current_org() {
            pages.push(self.website_page("Dashboard", &format!("/orgs/{org}/dashboard")));
        }
        pages.push(self.website_page("Account", "/account"));
        if self.session.user.role == AccountRole::Admin {
            pages.push(self.website_page("Settings", "/settings"));
        }
        pages
    }

    fn website_page(&self, label: &'static str, path: &str) -> SidebarMenuItem {
        let page = self.tools.api.address().page(path);
        SidebarMenuItem::new(label)
            .text_size(ROW_TEXT)
            .suffix(|_, cx| {
                icon("arrow-up-right")
                    .xsmall()
                    .text_color(cx.theme().muted_foreground)
            })
            .on_click(move |_, _, cx| cx.open_url(&page))
    }

    fn render_account(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let sign_out = self.tools.sign_out.read(cx);
        let failure = sign_out.failure();
        let button = Button::new("sign-out")
            .ghost()
            .small()
            .icon(icon("log-out"))
            .tooltip("Sign out")
            .accessibility_label("Sign out")
            .disabled(sign_out.is_sending())
            .on_click(cx.listener(|this, _, _, cx| {
                this.tools.sign_out.update(cx, SignOut::start);
            }));
        let login = Label::new(self.session.user.login.clone())
            .text_size(ROW_TEXT)
            .font_medium()
            .truncate();
        v_flex()
            .w_full()
            .pl_2()
            .gap_1()
            .when_some(failure, |account, failure| {
                account.child(failure_text(failure, cx).text_size(SMALL_TEXT))
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(login)
                    .child(button),
            )
    }
}

/// Un groupe de lignes et son titre. Celui de gpui-kit écrit le titre en 10,5 px et le colle au groupe du
/// dessus.
#[derive(Clone)]
struct Section {
    title: &'static str,
    rows: SidebarMenu,
    /// Il manque peut-être des lignes : de quoi les relire.
    read_again: Option<Rc<ClickHandler>>,
}

type ClickHandler = dyn Fn(&ClickEvent, &mut Window, &mut App);

impl Section {
    fn new(title: &'static str, rows: impl IntoIterator<Item = SidebarMenuItem>) -> Self {
        Self {
            title,
            rows: SidebarMenu::new().children(rows),
            read_again: None,
        }
    }
}

/// Cette barre ne se replie pas : elle est assez étroite pour rester ouverte à la plus petite taille de
/// fenêtre.
impl Collapsible for Section {
    fn collapsed(self, _: bool) -> Self {
        self
    }

    fn is_collapsed(&self) -> bool {
        false
    }
}

impl SidebarItem for Section {
    fn render(
        self,
        id: impl Into<ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let title = Label::new(self.title)
            .px_2()
            .text_size(SMALL_TEXT)
            .text_color(cx.theme().muted_foreground);
        v_flex()
            .id(id)
            .role(Role::Group)
            .aria_label(self.title)
            .gap_1p5()
            .pb_5()
            .child(title)
            .child(self.rows.render("rows", window, cx))
            .when_some(self.read_again, |section, read_again| {
                section.child(incomplete(read_again, cx))
            })
    }
}

fn incomplete(read_again: Rc<ClickHandler>, cx: &App) -> impl IntoElement {
    let button = Button::new("read-orgs-again")
        .link()
        .child(Label::new("Try again").text_size(SMALL_TEXT))
        .accessibility_label("Read the organizations again")
        .on_click(move |event, window, cx| read_again(event, window, cx));
    v_flex()
        .px_2()
        .items_start()
        .child(failure_text("The full list could not be read.", cx).text_size(SMALL_TEXT))
        .child(button)
}
