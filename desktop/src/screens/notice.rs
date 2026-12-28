//! Les messages qui prennent toute la fenêtre : rien d'autre n'est possible tant que ce n'est pas réglé.

use std::path::Path;

use gpui_kit::{
    App, ClickEvent, IntoElement, ParentElement, Styled, Window,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        h_flex,
        label::Label,
        v_flex,
    },
    prelude::FluentBuilder,
};

use crate::{
    config::{AddressProblem, ServerAddress},
    screens::{elements::Page, look::SMALL_TEXT},
    server_api::{ApiFailure, Refusal},
    server_types::ApiErrorCode,
};

/// L'application ne sait pas à quel serveur parler : elle nomme le fichier à remplir. Sans dossier
/// personnel (`file` absent), il ne reste que l'environnement.
pub fn address_notice(problem: AddressProblem, file: Option<&Path>, cx: &App) -> impl IntoElement {
    let (title, text) = match problem {
        AddressProblem::Missing => (
            "Which server should EasyActions use?",
            match file {
                Some(_) => "Write its address in this file, then open EasyActions again.",
                None => {
                    "Set its address in the environment of the program, then open EasyActions again."
                }
            },
        ),
        AddressProblem::NotAnAddress => (
            "This server address cannot be read",
            "It must be the address alone, with nothing after the host. Correct it, then open \
             EasyActions again.",
        ),
        AddressProblem::NotSecure => (
            "This server address is not secure",
            "It must start with https. Only a server on this computer can use http. Correct it, \
             then open EasyActions again.",
        ),
    };
    let line = |text: String| Label::new(text).selectable(true);
    let example = v_flex()
        .gap_1()
        .p_3()
        .rounded(cx.theme().radius_lg)
        .bg(cx.theme().muted)
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(SMALL_TEXT)
        .when_some(file, |example, file| {
            let path = line(file.display().to_string()).id("file");
            example.child(path.text_color(cx.theme().muted_foreground))
        })
        .child(line("APP_ORIGIN=https://easyactions.example.com".to_owned()).id("line"));
    Page::new(title).text(text).child(example)
}

/// Le serveur n'a pas répondu, ou pas comme EasyActions. Le navigateur, lui, montrera la cause exacte :
/// un certificat refusé, la page de connexion d'un réseau, le message d'un relais.
pub fn server_notice(
    failure: &ApiFailure,
    server: &ServerAddress,
    retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let is_setup_missing = matches!(
        failure,
        ApiFailure::Refused(Refusal {
            code: ApiErrorCode::SetupRequired,
            ..
        })
    );
    let opening = |id: &'static str, label: &'static str, path: &str| {
        let page = server.page(path);
        Button::new(id)
            .label(label)
            .on_click(move |_, _, cx| cx.open_url(&page))
    };
    let try_again = Button::new("try-again").label("Try again").on_click(retry);
    let actions = h_flex().gap_2();
    let actions = if is_setup_missing {
        actions
            .child(opening("open-setup", "Open the setup page", "/setup").primary())
            .child(try_again.outline())
    } else {
        actions
            .child(try_again.primary())
            .child(opening("open-in-browser", "Open in your browser", "/").outline())
    };
    Page::new(failure.heading())
        .text(failure.advice())
        .child(actions)
}
