//! Ce que le serveur répond à un lancement, et ce que l'application ose en dire : rien n'est jamais
//! supposé parti, ni supposé resté là.

mod support;

use std::time::Duration;

use gpui_kit::{Role, TestAppContext, px, size};
use serde_json::{Value, json};
use support::{
    answers::{ORGS, SESSION, list_repos, list_workflows, ready_server, repo, session, workflow},
    app::{TestApp, menu_item},
    computer::Computer,
    fake_server::{Answer, FakeServer},
    launches::{
        DISPATCH, POLL, ask_to_run, dispatched, end_session, launch_api, launch_both,
        launch_web_and_api, outcome, outcomes, runs, runs_of, sign_in_again, starts,
        tick_api_on_release, tick_web_on_main,
    },
};

/// Les lignes des résultats, telles qu'un lecteur d'écran les dit. Aucune : la fenêtre est fermée.
fn lines(app: &mut TestApp) -> Vec<String> {
    app.names(Role::ListItem)
}

/// Où en est tout ce qui a été lancé, dans la barre du bas.
#[track_caller]
fn assert_state(app: &mut TestApp, expected: &str) {
    assert_eq!(app.name_of("runs").as_deref(), Some(expected));
}

#[gpui_kit::test]
fn un_refus_dit_que_rien_n_a_demarre(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    let limited = json!({ "code": "rate_limited", "message": "…", "retryAfterSeconds": 90 });
    launch_api(&server, &mut app, Answer::refused_with(429, limited));
    let reason =
        "GitHub rate limit reached. GitHub asks to wait about 2 min before the next request.";
    app.assert_dialog("Nothing was started");
    app.assert_reads(reason);
    assert_eq!(lines(&mut app), ["api, CI, release, Not started"]);
    app.press("escape");
    assert_state(&mut app, "Nothing was started");
    // Tout est resté coché : on peut recommencer.
    assert_eq!(app.ticked(), ["api"]);
    let started = outcomes(&[dispatched("api", 11, "release", 902)]);
    server.answer(DISPATCH, started);
    ask_to_run(&mut app);
    app.click("start");
    assert_eq!(lines(&mut app), ["api, CI, release, Dispatched"]);
    app.assert_dialog("1 pipeline running");
    app.assert_hides(reason);
}

const TO_CHECK: &str = "api, CI, release, Unconfirmed: check GitHub";

/// Personne n'a répondu, un relais a répondu à la place du serveur, ou la réponse ne se comprend pas.
#[gpui_kit::test]
fn sans_confirmation_c_est_a_verifier_et_rien_ne_repart(cx: &mut TestAppContext) {
    let doubts = [
        Answer::cut(),
        Answer::refused(502, "upstream"),
        Answer::html(502),
        Answer::html(200),
    ];
    for answer in doubts {
        let server = ready_server();
        let mut app = Computer::signed_in(&server).open_app(&server, cx);
        let case = format!("{answer:?}");
        launch_api(&server, &mut app, answer);
        assert_eq!(lines(&mut app), [TO_CHECK], "{case}");
        app.assert_dialog("1 pipeline to check");
        app.assert_reads(
            "1 start was not confirmed. Check GitHub before running it again: it may already be running.",
        );
        app.let_time_pass(Duration::from_secs(600));
        assert_eq!(starts(&server), 1, "{case}");
        app.click(("open-run", 0));
        let page = "https://github.com/acme-cloud/api/actions";
        assert_eq!(app.cx.opened_url().as_deref(), Some(page));
        app.press("escape");
        assert_state(&mut app, "1 pipeline to check");
        // Il tourne peut-être déjà : il ne repart pas avec le reste.
        assert_eq!(app.ticked(), [] as [&str; 0]);
    }
}

#[gpui_kit::test]
fn un_doute_reste_sous_les_yeux_apres_un_autre_lancement(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    launch_api(&server, &mut app, Answer::cut());
    app.press("escape");
    server.answer(DISPATCH, outcomes(&[dispatched("web", 22, "main", 901)]));
    let done = runs(&[(901, "completed", Some("success"))]);
    server.answer(&runs_of("web"), done);
    tick_web_on_main(&mut app);
    app.click("run");
    app.assert_hides("not confirmed");
    app.type_text("acme-cloud");
    app.click("start");
    app.let_time_pass(POLL);
    assert_eq!(lines(&mut app), ["web, Deploy, main, Success", TO_CHECK]);
    app.assert_dialog("1 pipeline to check, 1 succeeded");
}

/// La question le rappelle avant que le même pipeline ne reparte.
#[gpui_kit::test]
fn relancer_un_doute_le_rappelle_d_abord(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    launch_web_and_api(&server, &mut app, Answer::cut());
    app.press("escape");
    app.click(("tick", 1));
    app.click("run");
    let one = "The last start in api was not confirmed. Check GitHub before running it again: it may already be running.";
    app.assert_reads(one);
    app.press("escape");
    app.click(("tick", 3));
    app.click("run");
    let both = "The last starts in api and web were not confirmed. Check GitHub before running them again: they may already be running.";
    app.assert_reads(both);
    app.press("escape");
    app.click(("tick", 3));
    let started = outcomes(&[dispatched("api", 11, "release", 902)]);
    server.answer(DISPATCH, started);
    ask_to_run(&mut app);
    app.click("start");
    let states = [
        "api, CI, release, Dispatched",
        "web, Deploy, main, Unconfirmed: check GitHub",
    ];
    assert_eq!(lines(&mut app), states);
    app.press("escape");
    // Le doute sur `api` est levé, et cet autre pipeline de `web` n'est pas celui qui tourne peut-être.
    app.click(("pipeline", 3));
    app.click(menu_item("CI, ci.yml"));
    app.click(("tick", 3));
    app.click(("tick", 1));
    app.click("run");
    app.assert_dialog("Run 2 pipelines?");
    app.assert_hides("not confirmed");
}

/// Le serveur a répondu, mais rien de clair pour ce pipeline-là.
#[gpui_kit::test]
fn une_issue_absente_ou_inconnue_est_a_verifier(cx: &mut TestAppContext) {
    let newer = outcome("api", 11, "release", json!({ "status": "paused" }));
    let other_branch = dispatched("api", 11, "main", 902);
    for answer in [outcomes(&[]), outcomes(&[newer]), outcomes(&[other_branch])] {
        let server = ready_server();
        let mut app = Computer::signed_in(&server).open_app(&server, cx);
        launch_api(&server, &mut app, answer);
        assert_eq!(lines(&mut app), [TO_CHECK]);
    }
}

/// `web` part avec `detail` ; le quota de GitHub s'épuise avant `api`.
fn launch_until_limited(detail: Value, server: &FakeServer, app: &mut TestApp) {
    let limited = json!({ "status": "not_attempted", "code": "rate_limited" });
    let answer = outcomes(&[
        outcome("web", 22, "main", detail),
        outcome("api", 11, "release", limited),
    ]);
    launch_web_and_api(server, app, answer);
}

/// Le reste, encore coché, se relance d'un geste. Ce qui tourne peut-être déjà ne repart pas avec lui.
#[gpui_kit::test]
fn seul_ce_qui_n_est_pas_parti_reste_coche(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    let in_doubt = json!({ "status": "unknown", "code": "timeout" });
    launch_until_limited(in_doubt, &server, &mut app);
    app.assert_dialog("1 pipeline to check, 1 not started");
    app.press("escape");
    assert_eq!(app.ticked(), ["api"]);
}

/// « Nothing was started » serait faux.
#[gpui_kit::test]
fn une_reussite_se_dit_a_cote_de_ce_qui_n_est_pas_parti(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    let done = runs(&[(901, "completed", Some("success"))]);
    server.answer(&runs_of("web"), done);
    let started = json!({ "status": "dispatched", "runId": 901, "htmlUrl": "https://github.example/runs/901" });
    launch_until_limited(started, &server, &mut app);
    app.assert_dialog("1 pipeline running, 1 not started");
    app.let_time_pass(POLL);
    app.assert_dialog("1 pipeline not started, 1 succeeded");
}

/// Ce que le serveur dit d'un pipeline, et les mots que la personne en lit.
fn outcomes_and_words() -> [(Value, &'static str); 13] {
    let refused = |code: &str| json!({ "status": "rejected", "code": code });
    let not_sent = |code: &str| json!({ "status": "not_attempted", "code": code });
    let unknown = |code: &str| json!({ "status": "unknown", "code": code });
    let untracked = json!({ "status": "dispatched", "runId": null, "htmlUrl": null });
    [
        (
            refused("no_dispatch_trigger"),
            "No workflow_dispatch trigger",
        ),
        (refused("missing_inputs"), "Needs inputs"),
        (refused("ref_not_found"), "Branch not found"),
        (refused("not_found"), "Workflow not found"),
        (refused("forbidden"), "Refused by GitHub"),
        (refused("unprocessable"), "Refused by GitHub"),
        (refused("sso_required"), "Single sign-on required"),
        // Une raison plus récente que cette version.
        (refused("blocked_by_policy"), "Refused by GitHub"),
        (not_sent("rate_limited"), "Not sent: rate limit"),
        (not_sent("unauthorized"), "Not sent: signed out"),
        (unknown("timeout"), "Unconfirmed: check GitHub"),
        (unknown("upstream"), "Unconfirmed: check GitHub"),
        (untracked, "Dispatched, not tracked"),
    ]
}

#[gpui_kit::test]
fn chaque_issue_se_dit_en_clair(cx: &mut TestAppContext) {
    let cases = outcomes_and_words();
    let server = ready_server();
    let name = |place: usize| format!("service-{place:02}");
    let repos: Vec<_> = (0..cases.len())
        .map(|place| repo(place as u64, &name(place)))
        .collect();
    list_repos(&server, "acme-cloud", &repos);
    let mut answer = Vec::new();
    for (place, (detail, _)) in cases.iter().enumerate() {
        let path = format!("acme-cloud/{}", name(place));
        list_workflows(&server, &path, "main", &[workflow(7, "CI", "ci.yml")]);
        answer.push(outcome(&name(place), 7, "main", detail.clone()));
    }
    // L'ordre de la réponse ne compte pas.
    answer.reverse();
    server.answer(DISPATCH, outcomes(&answer));
    let tall = size(px(1180.), px(1400.));
    let mut app = Computer::signed_in(&server).open_app_sized(&server, tall, cx);
    app.click("tick-all");
    app.click("run");
    app.type_text("acme-cloud");
    app.click("start");
    let expected = cases
        .iter()
        .enumerate()
        .map(|(place, (_, words))| format!("{}, CI, main, {words}", name(place)));
    assert_eq!(lines(&mut app), expected.collect::<Vec<_>>());
    app.assert_dialog("3 pipelines to check, 10 not started");
    app.assert_reads(
        "2 starts were not confirmed. Check GitHub before running them again: they may already be running.",
    );
}

#[gpui_kit::test]
fn une_session_finie_au_depart_ne_lance_rien(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    server.answer(SESSION, Answer::refused(401, "unauthorized"));
    launch_api(&server, &mut app, Answer::refused(401, "unauthorized"));
    app.assert_no_dialog();
    assert!(!app.has("runs"));
    sign_in_again("octo-test", &server, &mut app);
    assert_state(&mut app, "Nothing was started");
    assert_eq!(app.ticked(), ["api"]);
    assert_eq!(starts(&server), 1);
}

#[gpui_kit::test]
fn une_session_finie_pendant_le_suivi_le_reprend_au_retour(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    launch_both(&server, &mut app);
    end_session(&server, &runs_of("web"));
    app.let_time_pass(POLL);
    app.assert_no_dialog();
    server.answer(&runs_of("web"), runs(&[(901, "in_progress", None)]));
    let done = runs(&[(902, "completed", Some("success"))]);
    server.answer(&runs_of("api"), done);
    sign_in_again("octo-test", &server, &mut app);
    // On regarde tout de suite, sans attendre le prochain relevé.
    assert_state(&mut app, "1 pipeline running, 1 succeeded");
}

/// La session finit ailleurs que dans le suivi : il s'arrête aussi. Chaque relevé serait refusé.
#[gpui_kit::test]
fn sans_session_plus_rien_n_est_releve(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    launch_both(&server, &mut app);
    app.press("escape");
    end_session(&server, ORGS);
    app.press("f5");
    app.assert_reads("Your session has ended. Please sign in again.");
    server.forget_calls();
    app.let_time_pass(POLL * 10);
    assert!(server.calls().is_empty(), "{:?}", server.calls());
}

/// Deux refus se croisent. Le second, en retard, ne fait pas recommencer une connexion déjà en cours. Rejoué
/// dans plusieurs ordres.
#[gpui_kit::test(iterations = 8)]
fn un_refus_en_retard_ne_coupe_pas_la_connexion(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    tick_api_on_release(&server, &mut app);
    end_session(&server, ORGS);
    server.answer(DISPATCH, Answer::refused(401, "unauthorized"));
    ask_to_run(&mut app);
    app.click_only("start");
    app.press_only("escape");
    app.press_only("f5");
    let mut is_clicked = false;
    app.settle_watching(|app| {
        if !is_clicked && app.has("sign-in") {
            app.click_only("sign-in");
            is_clicked = true;
        }
    });
    app.assert_reads("Waiting for your browser");
    assert_eq!(starts(&server), 1);
}

/// La réponse d'un lancement arrive alors que la session vient de finir : elle compte quand même. Rejoué dans
/// plusieurs ordres, car les deux réponses se croisent.
#[gpui_kit::test(iterations = 8)]
fn une_session_finie_pendant_le_depart_ne_perd_pas_la_reponse(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    let api = outcomes(&[dispatched("api", 11, "release", 902)]);
    launch_api(&server, &mut app, api);
    app.press("escape");
    tick_web_on_main(&mut app);
    app.click("run");
    app.type_text("acme-cloud");
    let web = outcomes(&[dispatched("web", 22, "main", 901)]);
    server.answer(DISPATCH, web);
    end_session(&server, &runs_of("api"));
    app.click_only("start");
    app.let_time_pass(POLL);
    server.answer(&runs_of("api"), runs(&[(902, "in_progress", None)]));
    server.answer(&runs_of("web"), runs(&[(901, "queued", None)]));
    sign_in_again("octo-test", &server, &mut app);
    assert_state(&mut app, "2 pipelines running");
    assert_eq!(app.ticked(), [] as [&str; 0]);
    app.click("runs");
    let states = ["web, Deploy, main, Queued", "api, CI, release, In progress"];
    assert_eq!(lines(&mut app), states);
}

#[gpui_kit::test]
fn une_autre_personne_ne_voit_pas_ce_qui_a_ete_lance(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    launch_both(&server, &mut app);
    end_session(&server, &runs_of("web"));
    app.let_time_pass(POLL);
    sign_in_again("someone-else", &server, &mut app);
    assert!(!app.has("runs"));
    let row = "api, private, main, CI, Success 2 h ago";
    assert_eq!(app.rows()[0], row);
}

/// Le code du jour est redemandé au moment du départ : rien n'est parti, et la question se repose après.
#[gpui_kit::test]
fn le_code_du_jour_redemande_au_depart_ne_lance_rien(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    server.answer(SESSION, Answer::json(session("octo-test", "verify")));
    let asked = Answer::refused(403, "second_factor_required");
    launch_api(&server, &mut app, asked);
    app.assert_reads("Enter today's code");
    app.assert_no_dialog();
    server.answer(SESSION, Answer::json(session("octo-test", "verified")));
    app.type_text("123456");
    assert_state(&mut app, "Nothing was started");
    assert_eq!(app.ticked(), ["api"]);
}
