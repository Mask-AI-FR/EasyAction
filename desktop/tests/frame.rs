//! Le cadre autour du travail : la barre de gauche, la déconnexion, la fin d'une session, clair et sombre.

mod support;

use easyactions_desktop::{
    config::{Preferences, ThemeChoice},
    screens::workspace::default_org,
    window_options,
};
use gpui_kit::{TestAppContext, WindowDecorations, component::ActiveTheme};
use serde_json::{Value, json};
use support::{
    answers::{
        ORGS, SESSION, SIGN_OUT, orgs, ready_server, session, session_of, signed_out_server,
    },
    app::{TestApp, org, row},
    computer::{Computer, Vault},
    fake_server::{Answer, FakeServer},
};

const KEPT: &str = "pipliner_session=kept-session";
const ENDED: &str = "Your session has ended. Please sign in again.";

fn signed_in_computer(server: &FakeServer) -> Computer {
    Computer::with(Vault::holding(server, KEPT))
}

/// L'organisation ouverte, telle que la barre de gauche la montre.
fn opened_org(app: &mut TestApp, logins: &[&str]) -> Vec<String> {
    let is_open = |login: &&&str| {
        let row = app.find(org(login)).expect("an organization");
        row.selected() == Some(true)
    };
    logins
        .iter()
        .filter(is_open)
        .map(|login| login.to_string())
        .collect()
}

fn is_dark(app: &mut TestApp) -> bool {
    app.in_window(|_, cx| cx.theme().is_dark())
}

/// Le serveur ferme la session pendant le travail, et l'application s'en aperçoit.
fn end_session(server: &FakeServer, app: &mut TestApp) {
    server.answer(ORGS, Answer::refused(401, "unauthorized"));
    server.answer(SESSION, Answer::refused(401, "unauthorized"));
    app.press("f5");
    app.assert_reads(ENDED);
}

fn sign_in_as(login: &str, server: &FakeServer, app: &mut TestApp) {
    app.click("sign-in");
    server.answer(ORGS, Answer::json(orgs(&["acme-cloud", "octo-labs"])));
    server.answer(SESSION, Answer::json(session(login, "verified")));
    app.come_back_from_browser("code=one-time");
}

#[gpui_kit::test]
fn la_barre_de_gauche_montre_les_organisations_et_retient_la_derniere(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = signed_in_computer(&server);
    let both = ["acme-cloud", "octo-labs"];
    let mut app = computer.open_app(&server, cx);
    assert_eq!(opened_org(&mut app, &both), ["acme-cloud"]);
    app.click(org("octo-labs"));
    assert_eq!(opened_org(&mut app, &both), ["octo-labs"]);
    app.assert_reads("octo-labs");
    assert_eq!(computer.remembered().last_org.as_deref(), Some("octo-labs"));
    let mut app = computer.open_app(&server, cx);
    assert_eq!(opened_org(&mut app, &both), ["octo-labs"]);
}

/// Les mêmes exemples que le site (`domain/defaultOrg.ts`).
#[test]
fn l_organisation_ouverte_au_depart_est_celle_que_le_site_ouvrirait() {
    let examples: Value = serde_json::from_str(include_str!("domain_examples.json")).unwrap();
    for example in examples["defaultOrgs"].as_array().unwrap() {
        let logins: Vec<_> = example["logins"].as_array().unwrap().iter().collect();
        let logins = logins.iter().map(|login| login.as_str().unwrap());
        let opened = default_org(logins, example["remembered"].as_str());
        assert_eq!(opened.as_deref(), example["opened"].as_str(), "{example}");
    }
}

#[gpui_kit::test]
fn une_organisation_retenue_qui_n_est_plus_la_cede_la_place(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = signed_in_computer(&server);
    computer.remember(&Preferences {
        last_org: Some("left-last-week".to_owned()),
        ..Preferences::default()
    });
    let mut app = computer.open_app(&server, cx);
    assert!(!app.has(org("left-last-week")));
    assert_eq!(opened_org(&mut app, &["acme-cloud"]), ["acme-cloud"]);
}

#[gpui_kit::test]
fn les_liens_ouvrent_les_pages_du_site(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = signed_in_computer(&server).open_app(&server, cx);
    app.click(org("octo-labs"));
    for (link, page) in [
        ("Dashboard", "/orgs/octo-labs/dashboard"),
        ("Account", "/account"),
    ] {
        app.click(row(link));
        assert_eq!(app.cx.opened_url(), Some(server.address().page(page)));
    }
    assert!(!app.has(row("Settings")), "administrators only");
}

#[gpui_kit::test]
fn un_administrateur_a_le_lien_des_reglages(cx: &mut TestAppContext) {
    let server = ready_server();
    let admin = session_of("octo-test", "admin", "verified");
    server.answer(SESSION, Answer::json(admin));
    let mut app = signed_in_computer(&server).open_app(&server, cx);
    app.click(row("Settings"));
    assert_eq!(
        app.cx.opened_url(),
        Some(server.address().page("/settings"))
    );
}

#[gpui_kit::test]
fn sans_organisation_l_ecran_dit_comment_en_ajouter_une(cx: &mut TestAppContext) {
    let server = ready_server();
    server.answer(ORGS, Answer::json(orgs(&[])));
    let mut app = signed_in_computer(&server).open_app(&server, cx);
    app.assert_reads("No organization yet");
    app.click("install-app");
    let page = "https://github.com/apps/example/installations/new";
    assert_eq!(app.cx.opened_url().as_deref(), Some(page));
    server.answer(ORGS, Answer::json(orgs(&["acme-cloud"])));
    // Au clavier : le bouton disparaît, et le clavier passe à la liste.
    while app.find("reload").expect("the button").focused() != Some(true) {
        app.press("tab");
    }
    app.press("enter");
    assert_eq!(opened_org(&mut app, &["acme-cloud"]), ["acme-cloud"]);
    app.press("down");
    app.press("space");
    assert_eq!(app.ticked(), ["api"]);
}

#[gpui_kit::test]
fn un_lien_qui_n_est_pas_une_adresse_web_n_est_pas_propose(cx: &mut TestAppContext) {
    let server = ready_server();
    let odd = json!({ "orgs": [], "installUrl": "file:///etc/passwd" });
    server.answer(ORGS, Answer::json(odd));
    let mut app = signed_in_computer(&server).open_app(&server, cx);
    app.assert_reads("No organization yet");
    assert!(!app.has("install-app"));
}

#[gpui_kit::test]
fn des_organisations_illisibles_se_disent_et_se_retentent(cx: &mut TestAppContext) {
    let server = ready_server();
    server.answer(ORGS, Answer::refused(502, "upstream"));
    let mut app = signed_in_computer(&server).open_app(&server, cx);
    app.assert_reads("GitHub did not answer");
    server.answer(ORGS, Answer::json(orgs(&["acme-cloud"])));
    app.click("reload");
    assert_eq!(opened_org(&mut app, &["acme-cloud"]), ["acme-cloud"]);
}

#[gpui_kit::test]
fn sans_la_liste_l_organisation_retenue_reste_ouverte(cx: &mut TestAppContext) {
    let server = ready_server();
    server.answer(ORGS, Answer::refused(502, "upstream"));
    let computer = signed_in_computer(&server);
    computer.remember(&Preferences {
        last_org: Some("octo-labs".to_owned()),
        ..Preferences::default()
    });
    let mut app = computer.open_app(&server, cx);
    assert_eq!(opened_org(&mut app, &["octo-labs"]), ["octo-labs"]);
    assert_eq!(app.repo_names(), ["tools"]);
    app.assert_reads("The full list could not be read.");
    server.answer(ORGS, Answer::json(orgs(&["acme-cloud", "octo-labs"])));
    app.click("read-orgs-again");
    let both = ["acme-cloud", "octo-labs"];
    assert_eq!(opened_org(&mut app, &both), ["octo-labs"]);
    app.assert_hides("The full list could not be read.");
}

#[gpui_kit::test]
fn un_serveur_qui_se_tait_pendant_le_travail_se_dit_en_bas(cx: &mut TestAppContext) {
    let mut server = ready_server();
    let host = server.address().origin().replace("http://", "");
    let mut app = signed_in_computer(&server).open_app(&server, cx);
    app.assert_reads(&format!("Connected to {host}"));
    server.stop();
    app.press("f5");
    app.assert_reads(&format!("{host} does not answer"));
    assert!(app.has(org("octo-labs")), "what is known stays on screen");
    server.start_again();
    app.press("f5");
    app.assert_reads(&format!("Connected to {host}"));
}

#[gpui_kit::test]
fn la_meme_personne_retrouve_son_travail_apres_la_fin_de_sa_session(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = signed_in_computer(&server);
    let mut app = computer.open_app(&server, cx);
    app.click(org("octo-labs"));
    end_session(&server, &mut app);
    assert_eq!(computer.vault.held(&server), None);
    assert_eq!(computer.remembered(), Preferences::default());
    app.click("theme");
    sign_in_as("octo-test", &server, &mut app);
    let both = ["acme-cloud", "octo-labs"];
    assert_eq!(opened_org(&mut app, &both), ["octo-labs"]);
    let kept = Preferences {
        // Changé entre-temps : c'est le dernier choix qui compte.
        theme: ThemeChoice::Dark,
        last_org: Some("octo-labs".to_owned()),
        ..Preferences::default()
    };
    assert_eq!(computer.remembered(), kept);
}

#[gpui_kit::test]
fn une_autre_personne_ne_trouve_rien_de_la_premiere(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = signed_in_computer(&server);
    let mut app = computer.open_app(&server, cx);
    app.click(org("octo-labs"));
    end_session(&server, &mut app);
    sign_in_as("someone-else", &server, &mut app);
    let both = ["acme-cloud", "octo-labs"];
    assert_eq!(opened_org(&mut app, &both), ["acme-cloud"]);
    app.assert_hides("octo-test");
    assert!(!computer.memory_text().contains("octo-labs"));
}

#[gpui_kit::test]
fn le_code_du_jour_redemande_revient_au_meme_endroit(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = signed_in_computer(&server).open_app(&server, cx);
    app.click(org("octo-labs"));
    server.answer_once(ORGS, Answer::refused(403, "second_factor_required"));
    server.answer(SESSION, Answer::json(session("octo-test", "verify")));
    app.press("f5");
    app.assert_reads("Enter today's code");
    server.answer(SESSION, Answer::json(session("octo-test", "verified")));
    app.type_text("123456");
    let both = ["acme-cloud", "octo-labs"];
    assert_eq!(opened_org(&mut app, &both), ["octo-labs"]);
}

#[gpui_kit::test]
fn se_deconnecter_efface_tout_sauf_le_theme(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = signed_in_computer(&server);
    let mut app = computer.open_app(&server, cx);
    app.click("theme");
    app.click(org("octo-labs"));
    app.click("sign-out");
    assert!(app.has("sign-in"));
    app.assert_hides(ENDED);
    assert_eq!(server.calls_to(SIGN_OUT)[0].header("cookie"), Some(KEPT));
    assert_eq!(computer.vault.held(&server), None);
    let only_theme = Preferences {
        theme: ThemeChoice::Dark,
        ..Preferences::default()
    };
    assert_eq!(computer.remembered(), only_theme);
    // Même la personne qui revient repart de zéro : elle a demandé que tout soit oublié.
    sign_in_as("octo-test", &server, &mut app);
    let both = ["acme-cloud", "octo-labs"];
    assert_eq!(opened_org(&mut app, &both), ["acme-cloud"]);
}

/// Une session finit, la même personne revient, et se déconnecte avant même de donner son code.
#[gpui_kit::test]
fn se_deconnecter_avant_le_code_oublie_aussi_ce_qui_l_attendait(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = signed_in_computer(&server).open_app(&server, cx);
    app.click(org("octo-labs"));
    end_session(&server, &mut app);
    app.click("sign-in");
    server.answer(SESSION, Answer::json(session("octo-test", "verify")));
    app.come_back_from_browser("code=one-time");
    app.click("sign-out");
    sign_in_as("octo-test", &server, &mut app);
    let both = ["acme-cloud", "octo-labs"];
    assert_eq!(opened_org(&mut app, &both), ["acme-cloud"]);
}

#[gpui_kit::test]
fn une_deconnexion_ratee_laisse_connecte_et_le_dit(cx: &mut TestAppContext) {
    let mut server = ready_server();
    let computer = signed_in_computer(&server);
    let mut app = computer.open_app(&server, cx);
    server.stop();
    app.click("sign-out");
    app.assert_reads("Sign-out failed. Please try again.");
    assert!(app.has(org("acme-cloud")));
    assert_eq!(computer.vault.held(&server).as_deref(), Some(KEPT));
    server.start_again();
    app.click("sign-out");
    assert!(app.has("sign-in"));
}

/// Le message s'adressait à la personne d'avant.
#[gpui_kit::test]
fn une_deconnexion_ratee_ne_se_dit_pas_a_la_suivante(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = signed_in_computer(&server).open_app(&server, cx);
    server.answer_once(SIGN_OUT, Answer::cut());
    app.click("sign-out");
    app.assert_reads("Sign-out failed. Please try again.");
    end_session(&server, &mut app);
    sign_in_as("someone-else", &server, &mut app);
    app.assert_hides("Sign-out failed");
}

#[gpui_kit::test]
fn clair_et_sombre_suivent_le_systeme_jusqu_au_choix(cx: &mut TestAppContext) {
    // Le système de test est clair.
    let server = signed_out_server();
    let computer = Computer::new();
    let mut app = computer.open_app(&server, cx);
    assert!(!is_dark(&mut app));
    app.click("theme");
    assert!(is_dark(&mut app));
    assert_eq!(computer.remembered().theme, ThemeChoice::Dark);
    let mut app = computer.open_app(&server, cx);
    assert!(is_dark(&mut app));
    app.click("theme");
    assert!(!is_dark(&mut app));
    // Revenu à ce que le système montre : l'application le suit de nouveau.
    assert_eq!(computer.remembered().theme, ThemeChoice::System);
}

#[gpui_kit::test]
fn la_premiere_image_porte_deja_le_theme_retenu(cx: &mut TestAppContext) {
    let server = signed_out_server();
    // Le thème est commun à toutes les fenêtres d'un test : chaque ouverture doit poser le sien.
    for theme in [
        ThemeChoice::Dark,
        ThemeChoice::System,
        ThemeChoice::Dark,
        ThemeChoice::Light,
    ] {
        let computer = Computer::new();
        computer.remember(&Preferences {
            theme,
            ..Preferences::default()
        });
        let app = computer.open_app(&server, cx);
        assert_eq!(app.opened_dark, theme == ThemeChoice::Dark, "{theme:?}");
    }
}

#[gpui_kit::test]
fn la_fenetre_porte_le_nom_de_l_organisation(cx: &mut TestAppContext) {
    let server = signed_out_server();
    let computer = signed_in_computer(&server);
    let mut app = computer.open_app(&server, cx);
    assert_eq!(app.window_title().as_deref(), Some("EasyActions"));
    sign_in_as("octo-test", &server, &mut app);
    app.click(org("octo-labs"));
    assert_eq!(
        app.window_title().as_deref(),
        Some("octo-labs – EasyActions")
    );
}

/// Le dessin de l'engrenage dépasse de sa place, et ici de la fenêtre : c'est là qu'un arrondi aux points de
/// l'écran peut lui prendre une ligne. Un dessin qui n'est plus carré tourne de travers.
#[gpui_kit::test]
fn l_engrenage_du_titre_reste_carre_a_toutes_les_echelles(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = signed_in_computer(&server).open_app(&server, cx);
    for frame in ["the desktop's", "its own"] {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let gear = app.gear_size_at(scale);
            assert_eq!(gear.width, gear.height, "at {scale}, in {frame} frame");
        }
        app.draw_own_frame();
    }
}

/// Sinon, un bureau comme KDE ajoute sa barre de titre au-dessus de la nôtre.
#[gpui_kit::test]
fn la_fenetre_demande_a_dessiner_son_cadre(cx: &mut TestAppContext) {
    let options = cx.update(|cx| window_options(cx));
    assert_eq!(options.window_decorations, Some(WindowDecorations::Client));
}
