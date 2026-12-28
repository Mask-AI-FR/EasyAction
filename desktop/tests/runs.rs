//! Ce qui a été lancé, suivi jusqu'à sa fin : dans les résultats, dans la barre du bas et dans la liste.

mod support;

use std::time::Duration;

use gpui_kit::{Role, TestAppContext, point, px, size};
use serde_json::{Value, json};
use support::{
    answers::{
        SESSION, after_run, branch, list_branches, list_workflows, ready_server, session,
        signed_out_server, with, workflow,
    },
    app::{TestApp, list_item},
    computer::{Computer, Vault},
    fake_server::{Answer, FakeServer},
    launches::{
        DISPATCH, POLL, ask_to_run, dispatched, launch_api, launch_both, outcome, outcomes, runs,
        runs_of, starts, tick_api_on_release,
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

/// Ce que la liste dit d'`api`, sur la branche `release`.
fn api_row(app: &mut TestApp) -> String {
    let rows = app.rows();
    let start = "api, private, release, CI, ";
    let row = rows.iter().find_map(|row| row.strip_prefix(start));
    row.unwrap_or_else(|| panic!("{rows:?}")).to_owned()
}

#[gpui_kit::test]
fn chaque_pipeline_montre_son_etat_jusqu_a_sa_fin(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    assert!(!app.has("runs"), "nothing was started yet");
    launch_both(&server, &mut app);
    app.assert_dialog("2 pipelines running");
    let states = [
        "web, Deploy, main, Dispatched",
        "api, CI, release, Dispatched",
    ];
    assert_eq!(lines(&mut app), states);
    server.answer(&runs_of("web"), runs(&[(901, "in_progress", None)]));
    server.answer(&runs_of("api"), runs(&[(902, "queued", None)]));
    app.let_time_pass(POLL);
    let states = ["web, Deploy, main, In progress", "api, CI, release, Queued"];
    assert_eq!(lines(&mut app), states);
    // Fermer la fenêtre n'arrête rien.
    app.press("escape");
    app.assert_no_dialog();
    let rows = [
        "api, private, release, CI, Queued just now",
        "docs, private, main, No pipeline",
        "web, private, main, Deploy, In progress just now",
    ];
    assert_eq!(app.rows(), rows, "nothing is selected any more");
    let (success, failure) = (Some("success"), Some("failure"));
    server.answer(&runs_of("web"), runs(&[(901, "completed", success)]));
    server.answer(&runs_of("api"), runs(&[(902, "completed", failure)]));
    app.let_time_pass(POLL);
    assert_eq!(api_row(&mut app), "Failed just now");
    assert_state(&mut app, "1 pipeline failed, 1 succeeded");
    app.click("runs");
    let states = ["web, Deploy, main, Success", "api, CI, release, Failed"];
    assert_eq!(lines(&mut app), states);
}

/// Étroite, la barre du bas raccourcit l'avertissement, jamais l'état de ce qui tourne.
#[gpui_kit::test]
fn la_barre_du_bas_dit_en_entier_ce_qui_tourne(cx: &mut TestAppContext) {
    let widths = [720., 1180.].map(|width| {
        let server = signed_out_server();
        let window = size(px(width), px(480.));
        let mut app = Computer::with(Vault::missing()).open_app_sized(&server, window, cx);
        app.click("sign-in");
        server.answer(SESSION, Answer::json(session("octo-test", "verified")));
        app.come_back_from_browser("code=one-time");
        let started = outcomes(&[dispatched("api", 11, "release", 902)]);
        launch_api(&server, &mut app, started);
        app.press("escape");
        let host = server.address().origin().replace("http://", "");
        let mut end = px(0.);
        let widths = [
            &format!("Connected to {host}"),
            "1 pipeline running",
            "Sign-in not saved: your computer's secret storage does not answer",
            "Updated just now",
        ]
        .map(|text| {
            let place = app.place_of(text);
            assert!(place.left() >= end, "{text} at {width}: {place:?}");
            end = place.right();
            place.size.width
        });
        assert!(end <= px(width), "ends at {end:?} of {width}");
        [widths[1], widths[3]]
    });
    assert_eq!(widths[0], widths[1], "cut in the small window");
}

const KEEPS_RUNNING: &str = "Pipelines keep running when you close this window.";

#[gpui_kit::test]
fn fermer_pendant_le_depart_ne_perd_rien(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    server.answer(DISPATCH, outcomes(&[dispatched("api", 11, "release", 902)]));
    tick_api_on_release(&server, &mut app);
    ask_to_run(&mut app);
    app.click_only("start");
    app.assert_dialog("Starting 1 pipeline…");
    // Rien ne tourne encore.
    app.assert_hides(KEEPS_RUNNING);
    assert_eq!(lines(&mut app), ["api, CI, release, Starting…"]);
    app.press_only("escape");
    app.assert_no_dialog();
    assert_state(&mut app, "Starting 1 pipeline…");
    // Un départ à la fois.
    assert_eq!(app.ticked(), ["api"]);
    assert_eq!(app.name_of("run").as_deref(), Some("Starting…"));
    assert!(!app.can_run());
    app.press_only("ctrl-enter");
    app.settle();
    app.assert_no_dialog();
    assert_state(&mut app, "1 pipeline running");
    // Le clavier est revenu à la liste, sur la ligne qu'on venait de cocher.
    app.press("down");
    app.press("space");
    assert_eq!(app.ticked(), ["docs"]);
    app.click("runs");
    app.assert_reads(KEEPS_RUNNING);
    assert_eq!(lines(&mut app), ["api, CI, release, Dispatched"]);
    assert_eq!(starts(&server), 1);
}

/// `#`, `&` et `+` ont un sens dans une adresse : mal écrits, c'est une autre branche qu'on lirait.
#[gpui_kit::test]
fn un_nom_de_branche_inhabituel_part_tel_quel(cx: &mut TestAppContext) {
    let server = ready_server();
    let name = "feature/été#1+a&b";
    let branches = [branch("main", 1), branch(name, 2)];
    list_branches(&server, "acme-cloud/api", &branches);
    // Écrite à la main : c'est l'encodage de l'application qu'on vérifie.
    let encoded = "feature%2F%C3%A9t%C3%A9%231%2Ba%26b";
    let route = format!("GET /api/repos/acme-cloud/api/workflows?branch={encoded}");
    let read = json!({ "branch": name, "workflows": [workflow(11, "CI", "ci.yml")] });
    server.answer(&route, Answer::json(read));
    server.answer(DISPATCH, outcomes(&[dispatched("api", 11, name, 902)]));
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("branch", 1));
    app.click(list_item(name));
    app.click(("tick", 1));
    ask_to_run(&mut app);
    app.click("start");
    let sent = server.calls_to(DISPATCH)[0].json();
    assert_eq!(sent["targets"][0]["ref"], name);
    assert_eq!(lines(&mut app), [format!("api, CI, {name}, Dispatched")]);
}

/// « Close » prend la place du bouton qui lance : un double clic fermerait la fenêtre à peine apparue.
#[gpui_kit::test]
fn un_double_clic_ne_ferme_pas_les_resultats(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    tick_api_on_release(&server, &mut app);
    ask_to_run(&mut app);
    let start = app.find("start").expect("the button").bounds();
    let place = point(start.right() - px(20.), start.center().y);
    app.click_at(place, &[1]);
    let close = app.find("close-results").expect("the button").bounds();
    assert!(close.contains(&place), "{close:?} is not at {place:?}");
    app.click_at(place, &[2]);
    app.assert_dialog("Starting 1 pipeline…");
    app.click("close-results");
    app.assert_no_dialog();
}

#[gpui_kit::test]
fn seul_ce_qui_est_parti_se_decoche(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("tick", 2));
    let started = outcomes(&[dispatched("api", 11, "release", 902)]);
    launch_api(&server, &mut app, started);
    app.press("escape");
    assert_eq!(app.ticked(), ["docs"]);
}

#[gpui_kit::test]
fn chaque_ligne_ouvre_son_execution_ou_celles_du_depot(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    let opened = |app: &mut TestApp, line: u64| {
        app.click(("open-run", line));
        app.cx.opened_url().expect("a page")
    };
    launch_both(&server, &mut app);
    let run = "https://github.com/acme-cloud/web/actions/runs/901";
    assert_eq!(opened(&mut app, 0), run);
    app.press("escape");
    // GitHub a démarré l'une sans dire où, et refusé l'autre.
    let nowhere = with(
        dispatched("web", 22, "main", 911),
        json!({ "htmlUrl": null }),
    );
    let refused = json!({ "status": "rejected", "code": "missing_inputs" });
    let refused = outcome("api", 11, "release", refused);
    server.answer(DISPATCH, outcomes(&[nowhere, refused]));
    app.click(("tick", 3));
    app.click(("tick", 1));
    app.click("run");
    app.type_text("acme-cloud");
    app.click("start");
    let runs_page = |repo: &str| format!("https://github.com/acme-cloud/{repo}/actions");
    assert_eq!(opened(&mut app, 0), runs_page("web"));
    assert_eq!(opened(&mut app, 1), runs_page("api"));
    server.answer(&runs_of("web"), runs(&[(911, "queued", None)]));
    app.let_time_pass(POLL);
    assert_eq!(opened(&mut app, 0), "https://github.example/runs/911");
}

#[gpui_kit::test]
fn un_nouveau_lancement_garde_ce_qui_tourne_encore(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    launch_both(&server, &mut app);
    server.answer(&runs_of("web"), runs(&[(901, "in_progress", None)]));
    let done = runs(&[(902, "completed", Some("success"))]);
    server.answer(&runs_of("api"), done);
    app.let_time_pass(POLL);
    for run_id in [903, 904] {
        let again = dispatched("api", 11, "release", run_id);
        server.answer(DISPATCH, outcomes(&[again]));
        app.press("escape");
        app.click(("tick", 1));
        ask_to_run(&mut app);
        app.click("start");
        server.answer(&runs_of("api"), runs(&[(run_id, "queued", None)]));
        app.let_time_pass(POLL);
    }
    // Le même pipeline deux fois : chaque ligne a son exécution.
    let queued = "api, CI, release, Queued";
    let states = [queued, queued, "web, Deploy, main, In progress"];
    assert_eq!(lines(&mut app), states);
    app.assert_dialog("3 pipelines running");
}

/// Le pipeline d'`api` sur `release`, avec cette dernière exécution.
fn list_run(server: &FakeServer, id: u64, status: &str, conclusion: Option<&str>) {
    let ci = after_run(workflow(11, "CI", "ci.yml"), status, conclusion, 1);
    let run = with(ci["latestRun"].clone(), json!({ "id": id }));
    let ci: Value = with(ci, json!({ "latestRun": run }));
    list_workflows(server, "acme-cloud/api", "release", &[ci]);
}

#[gpui_kit::test]
fn la_liste_montre_la_plus_recente_des_executions(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    server.answer(&runs_of("api"), runs(&[]));
    let started = outcomes(&[dispatched("api", 11, "release", 902)]);
    launch_api(&server, &mut app, started);
    app.press("escape");
    assert_eq!(api_row(&mut app), "Dispatched");
    app.click(("run", 1));
    let run = "https://github.com/acme-cloud/api/actions/runs/902";
    assert_eq!(app.cx.opened_url().as_deref(), Some(run));
    // La liste, relue, ne connaît encore que l'exécution d'avant.
    list_run(&server, 850, "completed", Some("success"));
    app.press("f5");
    assert_eq!(api_row(&mut app), "Dispatched");
    // Ce qui a été lancé d'ici se relève avec le reste.
    server.answer(&runs_of("api"), runs(&[(902, "in_progress", None)]));
    app.press("f5");
    assert_eq!(api_row(&mut app), "In progress just now");
    // Quelqu'un d'autre en a lancé une depuis.
    list_run(&server, 950, "completed", Some("failure"));
    app.press("f5");
    assert_eq!(api_row(&mut app), "Failed 1 min ago");
}

/// Trois relevés manqués de suite, au rythme où ils s'espacent.
fn lose_sight(app: &mut TestApp) {
    for seconds in [5, 10, 20] {
        app.let_time_pass(Duration::from_secs(seconds));
    }
}

/// La liste répond avant le suivi : la ligne et la barre du bas l'apprennent ensemble.
#[gpui_kit::test]
fn une_execution_perdue_de_vue_se_retrouve_partout_a_la_fois(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    server.answer(&runs_of("api"), runs(&[(902, "in_progress", None)]));
    let started = outcomes(&[dispatched("api", 11, "release", 902)]);
    launch_api(&server, &mut app, started);
    app.press("escape");
    app.let_time_pass(POLL);
    server.answer(&runs_of("api"), Answer::refused(502, "upstream"));
    lose_sight(&mut app);
    assert_eq!(api_row(&mut app), "Status unknown just now");
    assert_state(&mut app, "1 pipeline to check");
    list_run(&server, 902, "completed", Some("failure"));
    app.press("f5");
    assert_eq!(api_row(&mut app), "Failed 2 min ago");
    assert_state(&mut app, "1 pipeline failed");
}

/// Perdue de vue, pas finie : sa ligne attend de dire comment.
#[gpui_kit::test]
fn un_nouveau_lancement_garde_ce_qu_on_a_perdu_de_vue(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    launch_both(&server, &mut app);
    let done = runs(&[(902, "completed", Some("success"))]);
    server.answer(&runs_of("api"), done);
    server.answer(&runs_of("web"), Answer::refused(502, "upstream"));
    lose_sight(&mut app);
    app.press("escape");
    assert_state(&mut app, "1 pipeline to check, 1 succeeded");
    let again = dispatched("api", 11, "release", 903);
    server.answer(DISPATCH, outcomes(&[again]));
    app.click(("tick", 1));
    ask_to_run(&mut app);
    app.click("start");
    let started = "api, CI, release, Dispatched";
    let states = [started, "web, Deploy, main, Status unknown"];
    assert_eq!(lines(&mut app), states);
    server.answer(&runs_of("web"), runs(&[(901, "in_progress", None)]));
    app.let_time_pass(POLL);
    assert_eq!(lines(&mut app), [started, "web, Deploy, main, In progress"]);
}
