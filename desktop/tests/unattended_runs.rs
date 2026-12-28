//! Une exécution que personne n'a lancée d'ici : sa ligne dit vrai jusqu'à la fin sans qu'on y touche, et
//! sans user le quota de GitHub, que la personne partage avec tous ses autres outils.

mod support;

use std::time::Duration;

use easyactions_desktop::run_tracker::now;
use gpui_kit::TestAppContext;
use jiff::SignedDuration;
use serde_json::json;
use support::{
    answers::{ORGS, after_run, list_repos, list_workflows, ready_server, repo, with, workflow},
    app::{TestApp, visible_texts},
    computer::Computer,
    fake_server::{Answer, FakeServer},
    launches::{dispatched, end_session, launch_api, outcomes, runs, runs_of},
};

const API_ON_MAIN: &str = "GET /api/repos/acme-cloud/api/workflows?branch=main";

/// La dernière exécution d'`api` sur `main`, démarrée il y a tant de minutes.
fn list_run(server: &FakeServer, status: &str, conclusion: Option<&str>, minutes: i64) {
    let ci = after_run(workflow(11, "CI", "ci.yml"), status, conclusion, minutes);
    list_workflows(server, "acme-cloud/api", "main", &[ci]);
}

fn api_row(app: &mut TestApp) -> String {
    let rows = app.rows();
    let row = rows[0].strip_prefix("api, private, main, CI, ");
    row.unwrap_or_else(|| panic!("{rows:?}")).to_owned()
}

/// Le temps passe comme en vrai, par petits pas : l'horloge de l'écran sonne toutes les trente secondes.
fn live(app: &mut TestApp, minutes: u32) {
    for _ in 0..minutes * 2 {
        app.let_time_pass(Duration::from_secs(30));
    }
}

#[gpui_kit::test]
fn sa_ligne_dit_sa_fin_sans_qu_on_y_touche(cx: &mut TestAppContext) {
    let server = ready_server();
    list_run(&server, "in_progress", None, 1);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    assert_eq!(api_row(&mut app), "In progress 1 min ago");
    list_run(&server, "completed", Some("failure"), 1);
    server.forget_calls();
    live(&mut app, 2);
    let screen = app.as_it_stands(visible_texts);
    assert!(screen.contains("Failed\n3 min ago"), "{screen}");
    // Finie, comme celles des autres lignes : plus rien ne se relit.
    live(&mut app, 60);
    assert_eq!(server.calls().len(), 1, "{:?}", server.calls());
}

/// Endormi, l'ordinateur arrête ses minuteries, mais pas l'heure. Remise à l'heure, elle peut reculer.
#[gpui_kit::test]
fn au_reveil_elle_se_relit_aussitot(cx: &mut TestAppContext) {
    let clock = cx.dispatcher.scheduler().clock();
    // Une nuit passe, puis l'heure est reculée d'autant.
    for (hours, state) in [(8, "Failed 8 h ago"), (-8, "Failed 2 min ago")] {
        let server = ready_server();
        list_run(&server, "in_progress", None, 1);
        let mut app = Computer::signed_in(&server).open_app(&server, cx);
        list_run(&server, "completed", Some("failure"), 1);
        let later = app.in_window(|_, cx| now(cx)) + SignedDuration::from_hours(hours);
        clock.set_utc_now(later.try_into().expect("a time the system can hold"));
        app.let_time_pass(Duration::from_secs(30));
        assert_eq!(api_row(&mut app), state);
    }
}

/// Certaines attendent des jours qu'on les approuve.
#[gpui_kit::test]
fn plus_elle_dure_moins_elle_se_relit(cx: &mut TestAppContext) {
    for (age, readings) in [(1, 10), (60, 2), (2 * 24 * 60, 1)] {
        let server = ready_server();
        list_run(&server, "waiting", None, age);
        let mut app = Computer::signed_in(&server).open_app(&server, cx);
        server.forget_calls();
        live(&mut app, 10);
        assert_eq!(server.calls().len(), readings, "started {age} min ago");
    }
}

#[gpui_kit::test]
fn une_relecture_manquee_ne_change_rien_et_recommence(cx: &mut TestAppContext) {
    let server = ready_server();
    list_run(&server, "in_progress", None, 1);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    server.answer(API_ON_MAIN, Answer::refused(502, "upstream"));
    server.forget_calls();
    live(&mut app, 3);
    assert_eq!(api_row(&mut app), "In progress 4 min ago");
    assert_eq!(server.calls().len(), 3, "no more often than the others");
    list_run(&server, "completed", Some("success"), 1);
    live(&mut app, 2);
    assert_eq!(api_row(&mut app), "Success 6 min ago");
}

#[gpui_kit::test]
fn une_relecture_demandee_dit_son_echec(cx: &mut TestAppContext) {
    let server = ready_server();
    list_run(&server, "in_progress", None, 1);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    server.answer(API_ON_MAIN, Answer::refused(502, "upstream"));
    live(&mut app, 1);
    assert!(!app.has(("retry", 1)));
    app.press("f5");
    assert!(app.has(("retry", 1)));
}

#[gpui_kit::test]
fn seules_les_lignes_a_l_ecran_se_relisent(cx: &mut TestAppContext) {
    let server = ready_server();
    let name = |id: u64| format!("service-{id:02}");
    let repos: Vec<_> = (0..60).map(|id| repo(id, &name(id))).collect();
    list_repos(&server, "acme-cloud", &repos);
    for id in 0..60 {
        let ci = after_run(workflow(id, "CI", "ci.yml"), "in_progress", None, 1);
        list_workflows(&server, &format!("acme-cloud/{}", name(id)), "main", &[ci]);
    }
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.scroll_rows(40);
    let shown = app.repo_names();
    server.forget_calls();
    live(&mut app, 2);
    let readings_of = |repo: &str| {
        let route = format!("GET /api/repos/acme-cloud/{repo}/workflows");
        server.calls_to(&route).len()
    };
    assert_eq!(readings_of(&shown[shown.len() / 2]), 2);
    assert_eq!(readings_of(&name(0)), 0, "read once, then scrolled away");
}

/// Son suivi la relève déjà, et bien plus souvent.
#[gpui_kit::test]
fn ce_qui_est_suivi_d_ici_ne_se_relit_pas(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    server.answer(&runs_of("api"), runs(&[(902, "in_progress", None)]));
    let started = outcomes(&[dispatched("api", 11, "release", 902)]);
    launch_api(&server, &mut app, started);
    app.press("escape");
    let ci = after_run(workflow(11, "CI", "ci.yml"), "in_progress", None, 0);
    let run = with(ci["latestRun"].clone(), json!({ "id": 902 }));
    let ci = with(ci, json!({ "latestRun": run }));
    list_workflows(&server, "acme-cloud/api", "release", &[ci]);
    app.press("f5");
    server.forget_calls();
    live(&mut app, 10);
    let list = "GET /api/repos/acme-cloud/api/workflows";
    assert_eq!(server.calls_to(list).len(), 0);
    assert!(server.calls_to(&runs_of("api")).len() > 50);
}

/// Chaque lecture serait refusée.
#[gpui_kit::test]
fn sans_session_rien_ne_se_relit(cx: &mut TestAppContext) {
    let server = ready_server();
    list_run(&server, "in_progress", None, 1);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    end_session(&server, ORGS);
    app.press("f5");
    app.assert_reads("Your session has ended. Please sign in again.");
    server.forget_calls();
    live(&mut app, 10);
    assert!(server.calls().is_empty(), "{:?}", server.calls());
}
