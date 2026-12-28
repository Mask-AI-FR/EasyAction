//! Ce qui précède le travail : joindre le serveur, se connecter, donner le code du jour. Chaque test
//! ouvre l'application entière devant un vrai serveur local, et se sert de l'écran comme une personne.

mod support;

use std::{
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};

use easyactions_desktop::config::{AddressProblem, Preferences, ThemeChoice};
use gpui_kit::TestAppContext;
use support::{
    answers::{CLAIM, SESSION, ready_server, session, signed_out_server},
    app::{TestApp, org},
    computer::{Computer, Vault},
    fake_server::{Answer, FakeServer},
    launches::{POLL, dispatched, end_session, launch_api, outcomes, runs_of, sign_in_again},
};

const WELCOME: &str =
    "Run and follow the GitHub Actions pipelines of your organizations, in one place.";
const KEPT: &str = "pipliner_session=kept-session";
const ENDED: &str = "Your session has ended. Please sign in again.";

fn is_working(app: &mut TestApp) -> bool {
    app.has(org("acme-cloud"))
}

#[gpui_kit::test]
fn sans_adresse_l_ecran_nomme_le_fichier_a_remplir(cx: &mut TestAppContext) {
    let computer = Computer::new();
    let file = computer.settings_file().display().to_string();
    let mut app = computer.open_app_at(Err(AddressProblem::Missing), cx);
    app.assert_reads("Which server should EasyActions use?");
    app.assert_reads(&file);
    app.assert_reads("APP_ORIGIN=https://easyactions.example.com");
}

#[gpui_kit::test]
fn sans_dossier_personnel_l_adresse_se_donne_dans_l_environnement(cx: &mut TestAppContext) {
    let mut app = Computer::without_home().open_app_at(Err(AddressProblem::Missing), cx);
    app.assert_reads(
        "Set its address in the environment of the program, then open EasyActions again.",
    );
    app.assert_reads("APP_ORIGIN=https://easyactions.example.com");
    app.assert_hides("this file");
}

#[gpui_kit::test]
fn sans_dossier_personnel_l_application_marche_sans_rien_retenir(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut computer = Computer::without_home();
    computer.vault = Vault::holding(&server, KEPT);
    let mut app = computer.open_app(&server, cx);
    assert!(is_working(&mut app));
    app.click("theme");
    app.click(org("acme-cloud"));
    assert!(is_working(&mut app));
    assert_eq!(computer.memory_text(), "");
}

#[gpui_kit::test]
fn une_adresse_refusee_dit_pourquoi(cx: &mut TestAppContext) {
    let reasons = [
        (
            AddressProblem::NotAnAddress,
            "This server address cannot be read",
        ),
        (
            AddressProblem::NotSecure,
            "This server address is not secure",
        ),
    ];
    for (problem, reason) in reasons {
        let computer = Computer::new();
        let mut app = computer.open_app_at(Err(problem), cx);
        app.assert_reads(reason);
        app.assert_reads("APP_ORIGIN");
    }
}

#[gpui_kit::test]
fn un_serveur_arrete_se_dit_et_se_retente(cx: &mut TestAppContext) {
    let mut server = signed_out_server();
    server.stop();
    let mut app = Computer::new().open_app(&server, cx);
    app.assert_reads("EasyActions is unreachable");
    app.click("open-in-browser");
    assert_eq!(app.cx.opened_url(), Some(server.address().page("/")));
    server.start_again();
    app.click("try-again");
    app.assert_reads(WELCOME);
}

#[gpui_kit::test]
fn une_adresse_qui_n_est_pas_easyactions_se_dit(cx: &mut TestAppContext) {
    let server = FakeServer::start();
    server.answer(SESSION, Answer::html(200));
    let mut app = Computer::new().open_app(&server, cx);
    app.assert_reads("This address does not answer like EasyActions");
    assert!(app.has("open-in-browser"));
}

#[gpui_kit::test]
fn un_serveur_pas_encore_installe_renvoie_vers_son_installation(cx: &mut TestAppContext) {
    let server = FakeServer::start();
    server.answer(SESSION, Answer::refused(503, "setup_required"));
    let mut app = Computer::new().open_app(&server, cx);
    app.assert_reads("EasyActions is not set up yet");
    app.click("open-setup");
    assert_eq!(app.cx.opened_url(), Some(server.address().page("/setup")));
}

#[gpui_kit::test]
fn une_session_gardee_ouvre_le_travail_sans_navigateur(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = Computer::with(Vault::holding(&server, KEPT));
    let mut app = computer.open_app(&server, cx);
    assert!(is_working(&mut app));
    assert_eq!(app.cx.opened_url(), None);
    let asked = server.calls_to(SESSION);
    assert_eq!(asked[0].header("cookie"), Some(KEPT));
}

#[gpui_kit::test]
fn une_session_refusee_efface_le_secret_et_les_choix(cx: &mut TestAppContext) {
    let server = signed_out_server();
    let computer = Computer::with(Vault::holding(&server, KEPT));
    computer.remember(&Preferences {
        theme: ThemeChoice::Dark,
        last_org: Some("acme-cloud".to_owned()),
        pipelines: [("acme-cloud/web".to_owned(), 7)].into(),
    });
    let mut app = computer.open_app(&server, cx);
    app.assert_reads(ENDED);
    assert_eq!(computer.vault.held(&server), None);
    let only_theme = Preferences {
        theme: ThemeChoice::Dark,
        ..Preferences::default()
    };
    assert_eq!(computer.remembered(), only_theme);
}

#[gpui_kit::test]
fn des_choix_qu_on_ne_peut_pas_reecrire_sont_effaces(cx: &mut TestAppContext) {
    let server = signed_out_server();
    let computer = Computer::with(Vault::holding(&server, KEPT));
    computer.remember(&Preferences {
        last_org: Some("acme-cloud".to_owned()),
        ..Preferences::default()
    });
    computer.forbid_writing();
    let mut app = computer.open_app(&server, cx);
    app.assert_reads(ENDED);
    assert_eq!(computer.memory_text(), "");
}

#[gpui_kit::test]
fn sans_session_gardee_rien_n_est_reproche_et_les_anciens_choix_sont_oublies(
    cx: &mut TestAppContext,
) {
    let server = signed_out_server();
    let computer = Computer::new();
    // Restés d'une personne dont la session n'avait pas pu être gardée.
    computer.remember(&Preferences {
        last_org: Some("acme-cloud".to_owned()),
        ..Preferences::default()
    });
    let mut app = computer.open_app(&server, cx);
    app.assert_reads(WELCOME);
    app.assert_hides(ENDED);
    assert_eq!(computer.remembered(), Preferences::default());
}

#[gpui_kit::test]
fn se_connecter_ouvre_le_navigateur_et_annuler_revient(cx: &mut TestAppContext) {
    let server = signed_out_server();
    let mut app = Computer::new().open_app(&server, cx);
    app.click("sign-in");
    let page = app.cx.opened_url().expect("a page in the browser");
    let start = server.address().page("/auth/desktop/start?port=");
    let port = page
        .strip_prefix(&start)
        .and_then(|rest| rest.split('&').next());
    let port: u16 = port.and_then(|text| text.parse().ok()).expect("a port");
    app.assert_reads("Waiting for your browser");
    assert!(!app.has("sign-in"));
    app.click("copy-address");
    let copied = app.cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied, Some(page));
    assert_eq!(
        app.name_of("copy-address").as_deref(),
        Some("Address copied")
    );
    app.click("cancel-sign-in");
    app.assert_reads(WELCOME);
    app.let_time_pass(Duration::from_millis(50));
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
}

#[gpui_kit::test]
fn apres_le_navigateur_la_session_est_gardee_et_le_code_du_jour_demande(cx: &mut TestAppContext) {
    let server = signed_out_server();
    let computer = Computer::new();
    let mut app = computer.open_app(&server, cx);
    app.click("sign-in");
    server.answer(SESSION, Answer::json(session("octo-test", "verify")));
    app.come_back_from_browser("code=one-time");
    app.assert_reads("Enter today's code");
    app.assert_reads("octo-test");
    assert_eq!(server.calls_to(CLAIM)[0].json()["code"], "one-time");
    let held = computer.vault.held(&server);
    assert_eq!(held.as_deref(), Some("pipliner_session=new-session"));
}

#[gpui_kit::test]
fn un_refus_ou_une_attente_trop_longue_revient_avec_sa_raison(cx: &mut TestAppContext) {
    let server = signed_out_server();
    let mut app = Computer::new().open_app(&server, cx);
    app.click("sign-in");
    app.come_back_from_browser("error=denied");
    app.assert_reads("You cancelled the authorization on GitHub.");
    app.click("sign-in");
    app.assert_hides("You cancelled the authorization on GitHub.");
    app.let_time_pass(Duration::from_secs(601));
    app.assert_reads("The sign-in took too long or was interrupted. Please try again.");
    assert!(app.has("sign-in"));
}

#[gpui_kit::test]
fn une_session_que_le_serveur_ne_donne_pas_laisse_a_la_connexion(cx: &mut TestAppContext) {
    let server = signed_out_server();
    server.answer(CLAIM, Answer::refused(401, "unauthorized"));
    let computer = Computer::new();
    let mut app = computer.open_app(&server, cx);
    app.click("sign-in");
    app.come_back_from_browser("code=already-used");
    app.assert_reads("The sign-in took too long or was interrupted. Please try again.");
    assert_eq!(computer.vault.held(&server), None);
}

/// Un seul clic lancerait ce que la première avait choisi.
#[gpui_kit::test]
fn la_personne_suivante_ne_trouve_ni_coche_ni_lancement(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    let started = outcomes(&[dispatched("api", 11, "release", 902)]);
    launch_api(&server, &mut app, started);
    app.press("escape");
    app.click(("tick", 2));
    assert_eq!(app.ticked(), ["docs"]);
    assert!(app.has("runs"));
    end_session(&server, &runs_of("api"));
    app.let_time_pass(POLL);
    sign_in_again("someone-else", &server, &mut app);
    assert_eq!(app.repo_names(), ["api", "docs", "web"]);
    assert_eq!(app.ticked(), Vec::<String>::new());
    assert!(!app.has("runs"));
}

#[gpui_kit::test]
fn sans_stockage_de_secrets_l_application_marche_et_le_dit(cx: &mut TestAppContext) {
    let server = signed_out_server();
    let mut app = Computer::with(Vault::missing()).open_app(&server, cx);
    app.click("sign-in");
    server.answer(SESSION, Answer::json(session("octo-test", "verified")));
    app.come_back_from_browser("code=one-time");
    assert!(is_working(&mut app));
    app.assert_reads("Sign-in not saved: your computer's secret storage does not answer");
}

#[gpui_kit::test]
fn un_stockage_verrouille_est_attendu_puis_la_session_s_ouvre(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = Computer::with(Vault::holding(&server, KEPT));
    computer.vault.lock_for(Duration::from_secs(12));
    let mut app = computer.open_app(&server, cx);
    app.let_time_pass(Duration::from_secs(6));
    app.assert_reads("Waiting for your computer's secret storage");
    app.let_time_pass(Duration::from_secs(7));
    assert!(is_working(&mut app));
}

#[gpui_kit::test]
fn un_stockage_muet_n_empeche_pas_de_se_connecter(cx: &mut TestAppContext) {
    let server = signed_out_server();
    for by_hand in [true, false] {
        let computer = Computer::with(Vault::holding(&server, KEPT));
        computer.vault.lock_for(Duration::from_secs(3600));
        let mut app = computer.open_app(&server, cx);
        app.let_time_pass(Duration::from_secs(6));
        if by_hand {
            app.click("sign-in-instead");
        } else {
            app.let_time_pass(Duration::from_secs(60));
        }
        app.assert_reads(WELCOME);
    }
}

#[gpui_kit::test]
fn une_session_fermee_ne_revient_pas_par_un_rangement_en_retard(cx: &mut TestAppContext) {
    let server = signed_out_server();
    let computer = Computer::new();
    let mut app = computer.open_app(&server, cx);
    app.click("sign-in");
    server.answer(SESSION, Answer::json(session("octo-test", "verify")));
    computer.vault.lock_for(Duration::from_secs(12));
    app.come_back_from_browser("code=one-time");
    // Le rangement de la session est parti, et attend encore quand la personne se déconnecte.
    computer.vault.lock_for(Duration::ZERO);
    app.click("sign-out");
    app.let_time_pass(Duration::from_secs(13));
    assert_eq!(computer.vault.held(&server), None);
}
