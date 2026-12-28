//! La liste des dépôts : ce qu'elle montre, ce qu'elle lit et quand, et ce qui reste quand une lecture
//! échoue.

mod support;

use std::time::Duration;

use gpui_kit::TestAppContext;
use serde_json::{Value, json};
use support::{
    answers::{
        ORGS, SESSION, after_run, ago, list_repos, list_workflows, ready_server, repo, session,
        with, workflow,
    },
    app::{TestApp, org},
    computer::Computer,
    fake_server::{Answer, FakeServer},
};

const ACME: &str = "GET /api/orgs/acme-cloud/repos";
const API: &str = "GET /api/repos/acme-cloud/api/workflows";
const READY: [&str; 3] = [
    "api, private, main, CI, Success 2 h ago",
    "docs, private, main, No pipeline",
    "web, private, main, Choose a pipeline",
];

/// Combien de fois cette route a été demandée depuis la dernière fois, ou depuis le début.
fn count(server: &FakeServer, route: &str) -> usize {
    server.calls_to(route).len()
}

/// Le pipeline d'`api`, tel que `READY` le montre.
fn ci() -> Value {
    let ci = workflow(11, "CI", "ci.yml");
    after_run(ci, "completed", Some("success"), 120)
}

#[gpui_kit::test]
fn chaque_ligne_dit_sa_branche_son_pipeline_et_sa_derniere_execution(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    assert_eq!(app.rows(), READY);
    app.assert_reads("Repositories\n3");
    app.assert_reads("Success\n2 h ago");
}

/// Mille dépôts, du plus récent au plus ancien, chacun avec un pipeline.
fn thousand_repos(server: &FakeServer) {
    let name = |id: u64| format!("service-{id:03}");
    let recent_first = |id: u64| {
        with(
            repo(id, &name(id)),
            json!({ "pushedAt": ago(id as i64 + 1) }),
        )
    };
    let repos: Vec<_> = (0..1_000).map(recent_first).collect();
    list_repos(server, "acme-cloud", &repos);
    for id in 0..1_000 {
        let ci = workflow(id, "CI", "ci.yml");
        let repo = format!("acme-cloud/{}", name(id));
        list_workflows(server, &repo, "main", &[ci]);
    }
}

/// Les lignes dont les pipelines ont été lus, dans l'ordre des appels.
fn rows_read(server: &FakeServer) -> Vec<usize> {
    let calls = server.calls();
    server.forget_calls();
    let row = |route: &str| {
        let (_, rest) = route.split_once("/acme-cloud/service-")?;
        rest.split('/').next()?.parse().ok()
    };
    calls.iter().filter_map(|call| row(&call.route)).collect()
}

/// Le k-ième appel ne peut concerner que l'une des k + 4 premières lignes : au-delà, une cinquième
/// lecture serait partie avant qu'une des quatre autres ne soit finie.
#[track_caller]
fn assert_four_at_a_time(read: &[usize], first: usize) {
    for (rank, row) in read.iter().enumerate() {
        assert!(*row < first + rank + 4, "call {rank}: {read:?}");
    }
}

#[gpui_kit::test]
fn seules_les_lignes_visibles_sont_lues_et_jamais_plus_de_quatre_a_la_fois(
    cx: &mut TestAppContext,
) {
    let server = ready_server();
    thousand_repos(&server);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.assert_reads("1000");
    let mut read = rows_read(&server);
    assert_four_at_a_time(&read, 0);
    read.sort_unstable();
    let on_screen = app.rows().len();
    assert!((10..30).contains(&on_screen), "{on_screen} rows on screen");
    assert_eq!(read, (0..on_screen).collect::<Vec<_>>());

    app.scroll_rows(500);
    let rows = app.rows();
    assert!(rows[0].starts_with("service-500, "), "{rows:?}");
    assert!(rows.iter().all(|row| row.ends_with("CI, No runs")));
    let mut read = rows_read(&server);
    let first = *read.iter().min().expect("rows read");
    assert_four_at_a_time(&read, first);
    read.sort_unstable();
    assert_eq!(read, (first..first + read.len()).collect::<Vec<_>>());
    assert!(first >= 499 && read.len() <= on_screen + 2, "{read:?}");
}

#[gpui_kit::test]
fn une_ligne_revue_dans_la_minute_n_est_pas_relue(cx: &mut TestAppContext) {
    let server = ready_server();
    thousand_repos(&server);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    server.forget_calls();
    app.scroll_rows(100);
    assert!(!rows_read(&server).contains(&0));
    app.let_time_pass(Duration::from_secs(40));
    app.scroll_rows(-100);
    assert_eq!(rows_read(&server), [] as [usize; 0]);
    app.scroll_rows(100);
    app.let_time_pass(Duration::from_secs(40));
    // Rien de fini ne se relit tout seul : le quota de GitHub se partage entre toutes les applications.
    assert_eq!(rows_read(&server), [] as [usize; 0]);
    app.scroll_rows(-100);
    assert!(rows_read(&server).contains(&0));
}

#[gpui_kit::test]
fn actualiser_relit_tout_sans_rien_effacer(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.assert_reads("Updated just now");
    app.let_time_pass(Duration::from_secs(125));
    app.assert_reads("Updated 2 min ago");
    server.forget_calls();
    let failed = after_run(
        workflow(11, "CI", "ci.yml"),
        "completed",
        Some("failure"),
        0,
    );
    list_workflows(&server, "acme-cloud/api", "main", &[failed]);
    app.press_only("f5");
    app.assert_reads("Updating…");
    assert_eq!(app.rows(), READY);
    app.settle();
    app.assert_reads("Updated just now");
    assert_eq!(
        app.rows()[0],
        "api, private, main, CI, Failed 2 min ago",
        "seen by the clock of this computer, two minutes later"
    );
    assert_eq!((count(&server, ACME), count(&server, API)), (1, 1));
    app.click("refresh");
    assert_eq!((count(&server, ACME), count(&server, API)), (2, 2));
}

#[gpui_kit::test]
fn garder_le_doigt_sur_f5_ne_multiplie_pas_les_lectures(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    server.forget_calls();
    for _ in 0..20 {
        app.press_only("f5");
    }
    app.settle();
    let counts = [ORGS, ACME, API].map(|route| count(&server, route));
    assert_eq!(counts, [1, 1, 1]);
}

/// Sans la liste, relire les lignes une à une n'apprendrait rien de plus, et userait le quota de GitHub quand
/// c'est lui qui refuse.
#[gpui_kit::test]
fn le_serveur_s_arrete_en_plein_travail_et_rien_ne_se_perd(cx: &mut TestAppContext) {
    let mut server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("tick", 1));
    let shown = app.rows();
    server.stop();
    app.let_time_pass(Duration::from_secs(125));
    app.press("f5");
    app.assert_reads("EasyActions is unreachable");
    app.assert_reads("Updated 2 min ago");
    app.assert_reads("1 selected");
    assert_eq!(app.rows(), shown);
    server.start_again();
    server.forget_calls();
    app.click("try-again");
    app.assert_hides("EasyActions is unreachable");
    app.assert_reads("Updated just now");
    assert_eq!((count(&server, ACME), count(&server, API)), (1, 1));
}

#[gpui_kit::test]
fn une_ligne_illisible_le_dit_et_se_relit_seule(cx: &mut TestAppContext) {
    let server = ready_server();
    server.answer(
        &format!("{API}?branch=main"),
        Answer::refused(502, "upstream"),
    );
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    let unreadable = "api, private, main, Unavailable";
    assert_eq!(app.rows(), [unreadable, READY[1], READY[2]]);
    let reason = app.name_of(("retry", 1));
    assert_eq!(
        reason.as_deref(),
        Some("GitHub did not answer. Read api again")
    );
    list_workflows(&server, "acme-cloud/api", "main", &[ci()]);
    server.forget_calls();
    app.click(("retry", 1));
    assert_eq!(app.rows(), READY);
    assert_eq!(server.calls().len(), 1);
}

#[gpui_kit::test]
fn une_liste_illisible_se_dit_et_se_retente(cx: &mut TestAppContext) {
    let server = ready_server();
    let refusal = json!({ "code": "rate_limited", "message": "", "retryAfterSeconds": 600 });
    server.answer(ACME, Answer::refused_with(429, refusal));
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.assert_reads("GitHub rate limit reached");
    app.assert_reads("GitHub asks to wait about 10 min before the next request.");
    list_repos(&server, "acme-cloud", &[repo(1, "api")]);
    app.click("try-again");
    assert_eq!(app.rows(), [READY[0]]);
}

#[gpui_kit::test]
fn une_organisation_a_authentification_unique_s_ouvre_depuis_l_application(
    cx: &mut TestAppContext,
) {
    let server = ready_server();
    let page = "https://github.com/orgs/acme-cloud/sso?authorization_request=abc";
    let refusal = |page: &str| json!({ "code": "sso_required", "message": "", "ssoUrl": page });
    server.answer(ACME, Answer::refused_with(403, refusal(page)));
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.assert_reads("Single sign-on required");
    app.click("authorize");
    assert_eq!(app.cx.opened_url().as_deref(), Some(page));
    server.answer(
        ACME,
        Answer::refused_with(403, refusal("file:///etc/passwd")),
    );
    app.click("try-again");
    assert!(!app.has("authorize"));
}

#[gpui_kit::test]
fn une_liste_coupee_par_le_serveur_le_dit(cx: &mut TestAppContext) {
    let server = ready_server();
    let body = json!({
        "org": "acme-cloud",
        "totalCount": 700,
        "truncated": true,
        "repos": [repo(1, "api"), repo(2, "docs")],
    });
    server.answer(ACME, Answer::json(body));
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.assert_reads("Showing the first 2 of 700 repositories");
}

#[gpui_kit::test]
fn une_organisation_sans_depot_dit_comment_en_ajouter(cx: &mut TestAppContext) {
    let server = ready_server();
    list_repos(&server, "acme-cloud", &[]);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.assert_reads("No repository");
    app.assert_reads("Add repositories to its installation on GitHub.");
    list_repos(&server, "acme-cloud", &[repo(1, "api")]);
    app.press("f5");
    assert_eq!(app.rows(), [READY[0]]);
}

#[gpui_kit::test]
fn changer_d_organisation_change_la_liste_et_decoche_tout(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("tick", 1));
    // Des lectures de la première organisation sont encore en route.
    app.press_only("f5");
    app.click_only(org("octo-labs"));
    app.assert_hides("api");
    app.settle();
    let tools = ["tools, private, main, CI, Success 2 h ago"];
    assert_eq!(app.rows(), tools);
    app.assert_hides("selected");
    app.click(org("acme-cloud"));
    assert_eq!(app.rows(), READY);
}

/// Rouvrir l'organisation déjà ouverte ne perd pas ce qui y est coché.
#[gpui_kit::test]
fn cliquer_sur_l_organisation_ouverte_ne_change_rien(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("tick", 1));
    app.click(org("acme-cloud"));
    app.assert_reads("1 selected");
}

/// Le serveur ferme la session, et c'est la ligne d'`api` qui l'apprend.
fn end_session(server: &FakeServer, app: &mut TestApp) {
    let route = format!("{API}?branch=main");
    server.answer(&route, Answer::refused(401, "unauthorized"));
    server.answer(SESSION, Answer::refused(401, "unauthorized"));
    app.press("f5");
    app.assert_reads("Your session has ended. Please sign in again.");
}

fn sign_in_again(server: &FakeServer, app: &mut TestApp, api_workflows: &[Value]) {
    app.click("sign-in");
    list_workflows(server, "acme-cloud/api", "main", api_workflows);
    server.answer(SESSION, Answer::json(session("octo-test", "verified")));
    app.come_back_from_browser("code=one-time");
}

#[gpui_kit::test]
fn une_ligne_refusee_ramene_a_la_connexion_puis_au_meme_endroit(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("tick", 3));
    end_session(&server, &mut app);
    let release = workflow(12, "Release", "release.yml");
    sign_in_again(&server, &mut app, &[release]);
    let back = [
        "api, private, main, Release, No runs",
        READY[1],
        "Selected, web, private, main, Choose a pipeline",
    ];
    assert_eq!(app.rows(), back);
}

/// Les lectures que la fin de la session a coupées repartent au retour, même quand la liste, elle, ne répond
/// pas : une ligne jamais lue resterait vide, sans rien dire.
#[gpui_kit::test]
fn une_ligne_jamais_lue_n_attend_pas_la_liste(cx: &mut TestAppContext) {
    let server = ready_server();
    let ended = || Answer::refused(401, "unauthorized");
    server.answer(&format!("{API}?branch=main"), ended());
    server.answer_once(SESSION, Answer::json(session("octo-test", "verified")));
    server.answer(SESSION, ended());
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.assert_reads("Your session has ended. Please sign in again.");
    server.answer(ACME, Answer::refused(502, "upstream"));
    sign_in_again(&server, &mut app, &[ci()]);
    app.assert_reads("GitHub did not answer");
    assert_eq!(app.rows(), READY);
    app.assert_hides("Updating…");
}
