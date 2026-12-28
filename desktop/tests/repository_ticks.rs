//! Les cases de la liste des dépôts, à la souris et au clavier, et ce que le bouton annonce.

mod support;

use std::time::Duration;

use gpui_kit::{Role, TestAppContext};
use serde_json::json;
use support::{
    answers::{ago, api_branches, list_repos, list_workflows, ready_server, repo, with, workflow},
    app::{TestApp, list_item, menu_item},
    computer::Computer,
    fake_server::{Answer, FakeServer},
};

#[gpui_kit::test]
fn cocher_compte_ce_qui_partira(cx: &mut TestAppContext) {
    let server = ready_server();
    api_branches(&server);
    let ci = workflow(11, "CI", "ci.yml");
    list_workflows(&server, "acme-cloud/api", "release", &[ci]);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.assert_hides("selected");
    assert!(!app.can_run());
    app.click(("tick", 1));
    assert_eq!(app.ticked(), ["api"]);
    app.assert_reads("1 selected");
    app.assert_reads("1 on the default branch");
    assert_eq!(app.name_of("run").as_deref(), Some("Run 1 pipeline"));
    app.click(("branch", 1));
    app.click(list_item("release"));
    assert_eq!(app.ticked(), ["api"], "another branch keeps the tick");
    app.assert_hides("on the default branch");
    // `docs` n'a aucun pipeline, et celui de `web` n'est pas choisi : eux ne lanceraient rien.
    app.click(("tick", 2));
    app.click(("tick", 3));
    app.assert_reads("3 selected");
    assert_eq!(app.name_of("run").as_deref(), Some("Run 1 pipeline"));
    app.assert_hides("on the default branch");
    app.click(("pipeline", 3));
    app.click(menu_item("CI, ci.yml"));
    assert_eq!(app.name_of("run").as_deref(), Some("Run 2 pipelines"));
    app.click("clear");
    assert_eq!(app.ticked(), [] as [&str; 0]);
    app.assert_hides("selected");
}

#[gpui_kit::test]
fn la_case_du_titre_coche_les_lignes_qui_correspondent(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    let state = |app: &mut TestApp| {
        let tick = app.find("tick-all").expect("the header's box");
        match (tick.indeterminate(), tick.checked()) {
            (Some(true), _) => "some",
            (_, Some(true)) => "all",
            _ => "none",
        }
    };
    assert_eq!(state(&mut app), "none");
    app.click("tick-all");
    assert_eq!(app.ticked(), ["api", "docs", "web"]);
    assert_eq!(state(&mut app), "all");
    app.click(("tick", 2));
    assert_eq!(state(&mut app), "some");
    app.click("clear");
    app.press("ctrl-f");
    app.type_text("d");
    assert_eq!(app.repo_names(), ["docs"]);
    app.click("tick-all");
    app.press("escape");
    assert_eq!(app.ticked(), ["docs"]);
    app.press("ctrl-f");
    app.type_text("d");
    app.click("tick-all");
    app.press("escape");
    assert_eq!(app.ticked(), [] as [&str; 0]);
}

#[gpui_kit::test]
fn au_clavier_espace_coche_la_ligne_courante(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    // La liste a le clavier dès qu'elle arrive.
    app.press("down");
    app.press("down");
    app.press("space");
    assert_eq!(app.ticked(), ["docs"]);
    app.press("up");
    app.press("space");
    assert_eq!(app.ticked(), ["api", "docs"]);
    app.press("space");
    assert_eq!(app.ticked(), ["docs"]);
}

/// `Tab` passe par les contrôles de la ligne courante, pas par ceux de toutes les lignes.
#[gpui_kit::test]
fn au_clavier_la_ligne_courante_donne_acces_a_sa_branche(cx: &mut TestAppContext) {
    let server = ready_server();
    api_branches(&server);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.press("down");
    let focused = |app: &mut TestApp, name: &'static str| {
        let part = app.find((name, 1)).expect("a part of the first row");
        part.focused() == Some(true)
    };
    let mut reached = Vec::new();
    for _ in 0..5 {
        app.press("tab");
        let parts = ["tick", "repo", "branch", "run"];
        reached.extend(parts.into_iter().find(|name| focused(&mut app, name)));
    }
    assert_eq!(reached, ["tick", "repo", "branch", "run"]);
    while !focused(&mut app, "branch") {
        app.press("shift-tab");
    }
    app.press("enter");
    assert_eq!(app.names(Role::ListItem).len(), 4);
    app.press("escape");
    assert!(focused(&mut app, "branch"), "back where it was");
    // Sur un bouton de la ligne, la barre d'espace est à lui : elle ne coche rien.
    app.press("shift-tab");
    assert!(focused(&mut app, "repo"));
    app.press("space");
    let page = "https://github.com/acme-cloud/api";
    assert_eq!(app.cx.opened_url().as_deref(), Some(page));
    assert_eq!(app.ticked(), [] as [&str; 0]);
}

#[gpui_kit::test]
fn plus_de_depots_que_la_limite_se_dit_avant_de_lancer(cx: &mut TestAppContext) {
    let server = ready_server();
    // La limite de `session()` est de 50.
    let repos: Vec<_> = (0..51)
        .map(|id| repo(id, &format!("service-{id:02}")))
        .collect();
    list_repos(&server, "acme-cloud", &repos);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click("tick-all");
    app.assert_reads("51 selected");
    app.assert_reads("One run is limited to 50 pipelines. Deselect some repositories.");
    assert!(!app.can_run());
    app.click(("tick", 0));
    app.assert_hides("One run is limited");
    assert!(app.can_run());
    app.click(("tick", 0));
    app.assert_reads("One run is limited");
    // On sait maintenant que celle-ci ne lancera rien : elle ne compte plus.
    list_workflows(&server, "acme-cloud/service-00", "main", &[]);
    app.click(("retry", 0));
    app.assert_reads("51 selected");
    app.assert_hides("One run is limited");
    assert!(app.can_run());
}

/// Quarante dépôts, chacun avec un pipeline : la fenêtre n'en montre qu'une partie.
fn forty_repos(server: &FakeServer) {
    let recent_first = |id: u64| {
        let name = format!("service-{id:02}");
        with(repo(id, &name), json!({ "pushedAt": ago(id as i64 + 1) }))
    };
    let repos: Vec<_> = (0..40).map(recent_first).collect();
    list_repos(server, "acme-cloud", &repos);
    for id in 0..40 {
        let name = format!("acme-cloud/service-{id:02}");
        list_workflows(server, &name, "main", &[workflow(id, "CI", "ci.yml")]);
    }
}

const API: &str = "GET /api/repos/acme-cloud/api/workflows";
const LAST: &str = "GET /api/repos/acme-cloud/service-39/workflows";

/// Les lignes cochées hors de l'écran n'ont jamais été lues : elles le sont avant de lancer.
#[gpui_kit::test]
fn lancer_lit_d_abord_ce_qui_manque(cx: &mut TestAppContext) {
    let server = ready_server();
    forty_repos(&server);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click("tick-all");
    assert_eq!(app.name_of("run").as_deref(), Some("Run pipelines"));
    assert_eq!(server.calls_to(LAST).len(), 0);
    app.click_only("run");
    assert_eq!(app.name_of("run").as_deref(), Some("Reading pipelines…"));
    assert!(!app.can_run());
    app.settle();
    assert_eq!(server.calls_to(LAST).len(), 1);
    assert_eq!(app.name_of("run").as_deref(), Some("Run 40 pipelines"));
}

/// Ce qui partirait n'est plus ce que la personne avait sous les yeux en cliquant.
#[gpui_kit::test]
fn changer_une_case_pendant_la_lecture_annule_le_lancement(cx: &mut TestAppContext) {
    let server = ready_server();
    forty_repos(&server);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click("tick-all");
    app.click_only("run");
    app.click_only(("tick", 0));
    assert_eq!(app.name_of("run").as_deref(), Some("Run pipelines"));
    app.settle();
    assert_eq!(server.calls_to(LAST).len(), 0, "nobody waits for it");
    assert!(app.can_run());
}

/// Ce qui partira se décide sur ce que GitHub dit maintenant, pas sur ce qu'il disait il y a dix minutes.
#[gpui_kit::test]
fn lancer_relit_ce_qui_est_ancien_ou_qui_a_echoue(cx: &mut TestAppContext) {
    const DOCS: &str = "GET /api/repos/acme-cloud/docs/workflows";
    let server = ready_server();
    server.answer(
        &format!("{DOCS}?branch=main"),
        Answer::refused(502, "upstream"),
    );
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("tick", 1));
    app.click(("tick", 2));
    app.assert_reads("Unavailable");
    let read = |server: &FakeServer| {
        let counts = [API, DOCS].map(|route| server.calls_to(route).len());
        server.forget_calls();
        counts
    };
    read(&server);
    app.click_only("run");
    app.assert_hides("Unavailable");
    app.settle();
    app.assert_reads("Unavailable");
    assert_eq!(
        read(&server),
        [0, 1],
        "read less than a minute ago, or failed"
    );
    app.click("cancel");
    app.let_time_pass(Duration::from_secs(61));
    app.press("ctrl-enter");
    assert_eq!(read(&server), [1, 1]);
}

/// Un dépôt supprimé ne reste pas coché en cachette : revenu, il partirait sans que personne l'ait demandé.
#[gpui_kit::test]
fn un_depot_disparu_se_decoche_et_celui_qui_prend_sa_place_est_lu(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("tick", 3));
    let before = [repo(1, "api"), repo(2, "docs"), repo(3, "web")];
    let after = [repo(1, "api"), repo(5, "cli"), repo(2, "docs")];
    list_repos(&server, "acme-cloud", &after);
    list_workflows(
        &server,
        "acme-cloud/cli",
        "main",
        &[workflow(51, "CI", "ci.yml")],
    );
    app.press("f5");
    assert_eq!(app.repo_names(), ["api", "cli", "docs"]);
    assert_eq!(app.rows()[1], "cli, private, main, CI, No runs");
    app.assert_hides("selected");
    list_repos(&server, "acme-cloud", &before);
    app.press("f5");
    assert_eq!(app.repo_names(), ["api", "docs", "web"]);
    assert_eq!(app.ticked(), [] as [&str; 0]);
}
