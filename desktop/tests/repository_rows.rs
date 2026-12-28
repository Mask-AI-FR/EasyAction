//! Une ligne de la liste des dépôts : ce qu'elle dit, et le pipeline et la branche qu'on y choisit.

mod support;

use std::{collections::BTreeMap, time::Duration};

use gpui_kit::{Role, TestAppContext};
use serde_json::json;
use support::{
    answers::{
        after_run, api_branches, branch, list_branches, list_repos, list_workflows, ready_server,
        repo, with, workflow,
    },
    app::{list_item, menu_item, visible_texts},
    computer::Computer,
    fake_server::Answer,
};

const BRANCHES: &str = "GET /api/repos/acme-cloud/api/branches";

/// Personne ne touche à rien, et ce qui est écrit reste vrai.
#[gpui_kit::test]
fn les_ages_avancent_d_eux_memes(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.assert_reads("Success\n2 h ago");
    app.let_time_pass(Duration::from_secs(60 * 60));
    let screen = app.as_it_stands(visible_texts);
    assert!(screen.contains("Success\n3 h ago"), "{screen}");
    assert!(screen.contains("Updated 1 h ago"), "{screen}");
}

/// Un point d'écart entre deux textes côte à côte se voit, répété à chaque ligne.
#[gpui_kit::test]
fn l_age_est_a_la_hauteur_de_l_etat(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    let (state, age) = (app.place_of("Success"), app.place_of("2 h ago"));
    assert_eq!(age.top(), state.top());
    assert_eq!(age.bottom(), state.bottom());
}

#[gpui_kit::test]
fn une_ligne_dit_l_etat_de_la_derniere_execution_en_un_mot(cx: &mut TestAppContext) {
    let server = ready_server();
    let ci = || workflow(5, "CI", "ci.yml");
    let states = [
        (
            after_run(ci(), "completed", Some("failure"), 10),
            "Failed 10 min ago",
        ),
        (
            after_run(ci(), "in_progress", None, 0),
            "In progress just now",
        ),
        (
            after_run(ci(), "waiting", None, 24 * 60),
            "Waiting for approval 1 day ago",
        ),
        (ci(), "No runs"),
    ];
    let repos: Vec<_> = (0..states.len() as u64)
        .map(|id| repo(id, &format!("service-{id}")))
        .collect();
    list_repos(&server, "acme-cloud", &repos);
    for (id, (workflow, _)) in states.iter().enumerate() {
        let name = format!("acme-cloud/service-{id}");
        list_workflows(&server, &name, "main", std::slice::from_ref(workflow));
    }
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    let rows = app.rows();
    for (id, (_, state)) in states.iter().enumerate() {
        let expected = format!("service-{id}, private, main, CI, {state}");
        assert_eq!(rows[id], expected);
    }
}

#[gpui_kit::test]
fn le_nom_et_l_execution_s_ouvrent_sur_github(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("repo", 1));
    let page = "https://github.com/acme-cloud/api";
    assert_eq!(app.cx.opened_url().as_deref(), Some(page));
    app.click(("run", 1));
    let page = "https://github.com/acme-cloud/repo/actions/runs/1100";
    assert_eq!(app.cx.opened_url().as_deref(), Some(page));
}

#[gpui_kit::test]
fn un_nom_dont_l_adresse_n_est_pas_du_web_n_est_pas_un_lien(cx: &mut TestAppContext) {
    let server = ready_server();
    let odd = with(repo(1, "api"), json!({ "htmlUrl": "file:///etc/passwd" }));
    list_repos(&server, "acme-cloud", &[odd]);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.assert_reads("api");
    assert!(!app.has(("repo", 1)));
}

// ---- Le pipeline ----

#[gpui_kit::test]
fn un_seul_pipeline_actif_est_pris_d_office(cx: &mut TestAppContext) {
    let server = ready_server();
    let stopped = with(
        workflow(12, "Nightly", "nightly.yml"),
        json!({ "state": "disabled_manually" }),
    );
    let ci = workflow(11, "CI", "ci.yml");
    list_workflows(&server, "acme-cloud/api", "main", &[stopped, ci]);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    assert_eq!(app.rows()[0], "api, private, main, CI, No runs");
}

#[gpui_kit::test]
fn le_pipeline_choisi_est_retenu_apres_un_redemarrage(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = Computer::signed_in(&server);
    let mut app = computer.open_app(&server, cx);
    app.assert_reads("Choose a pipeline");
    app.click(("pipeline", 3));
    let offered = app.names(Role::MenuItem);
    assert_eq!(offered, ["CI, ci.yml", "Deploy, deploy.yml"]);
    app.click(menu_item("Deploy, deploy.yml"));
    let chosen = "web, private, main, Deploy, No runs";
    assert_eq!(app.rows()[2], chosen);
    let kept = BTreeMap::from([("acme-cloud/web".to_owned(), 22)]);
    assert_eq!(computer.remembered().pipelines, kept);
    let mut app = computer.open_app(&server, cx);
    assert_eq!(app.rows()[2], chosen);
    app.click(("pipeline", 3));
    let item = app.find(menu_item("Deploy, deploy.yml")).expect("an item");
    assert_eq!(item.checked(), Some(true));
}

// ---- La branche ----

#[gpui_kit::test]
fn les_branches_se_lisent_a_l_ouverture_et_se_cherchent(cx: &mut TestAppContext) {
    let server = ready_server();
    api_branches(&server);
    let failed = after_run(
        workflow(11, "CI", "ci.yml"),
        "completed",
        Some("failure"),
        5,
    );
    list_workflows(&server, "acme-cloud/api", "feature/login", &[failed]);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    assert_eq!(server.calls_to(BRANCHES).len(), 0);
    app.click(("branch", 1));
    assert_eq!(server.calls_to(BRANCHES).len(), 1);
    let all = [
        "main (default)",
        "feature/login",
        "release",
        "OPS-12-cleanup",
    ];
    assert_eq!(app.names(Role::ListItem), all);
    app.assert_reads("release\n1 month ago");
    app.assert_reads("OPS-12-cleanup\n1 year ago");
    app.type_text("ops");
    assert_eq!(app.names(Role::ListItem), ["OPS-12-cleanup"]);
    app.press("ctrl-a");
    app.type_text("LOG");
    assert_eq!(app.names(Role::ListItem), ["feature/login"]);
    app.press("enter");
    assert_eq!(
        app.names(Role::ListItem),
        [] as [&str; 0],
        "the list closes"
    );
    assert_eq!(
        app.rows()[0],
        "api, private, feature/login, CI, Failed 5 min ago"
    );
    app.press("down");
    app.press("space");
    assert_eq!(app.ticked(), ["api"], "the list has the keyboard again");
}

#[gpui_kit::test]
fn revenir_a_la_branche_par_defaut_d_un_clic(cx: &mut TestAppContext) {
    let server = ready_server();
    api_branches(&server);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("branch", 1));
    app.click(list_item("release"));
    // Le serveur de test ne connaît pas les pipelines de cette branche.
    assert_eq!(app.rows()[0], "api, private, release, Unavailable");
    let reason = app.name_of(("retry", 1));
    assert_eq!(
        reason.as_deref(),
        Some("Not found on GitHub. Read api again")
    );
    app.click(("branch", 1));
    let current = app.names(Role::ListItem);
    assert_eq!(current[..2], ["main (default)", "feature/login"]);
    app.click(list_item("main (default)"));
    assert_eq!(app.rows()[0], "api, private, main, CI, Success 2 h ago");
}

/// La réponse de la branche quittée arrive trop tard : montrée, elle ferait croire à un autre pipeline.
#[gpui_kit::test]
fn changer_d_avis_sur_la_branche_ne_montre_jamais_l_autre(cx: &mut TestAppContext) {
    let server = ready_server();
    api_branches(&server);
    let other = workflow(12, "Release", "release.yml");
    list_workflows(&server, "acme-cloud/api", "release", &[other]);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("branch", 1));
    app.click_only(list_item("release"));
    app.click_only(("branch", 1));
    app.click_only(list_item("main (default)"));
    app.settle_watching(|app| app.assert_hides("Release"));
    assert_eq!(app.rows()[0], "api, private, main, CI, Success 2 h ago");
}

#[gpui_kit::test]
fn une_branche_choisie_puis_supprimee_reste_en_tete(cx: &mut TestAppContext) {
    let server = ready_server();
    api_branches(&server);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("branch", 1));
    app.click(list_item("release"));
    list_branches(&server, "acme-cloud/api", &[branch("main", 1)]);
    app.press("f5");
    app.click(("branch", 1));
    assert_eq!(app.names(Role::ListItem), ["release", "main (default)"]);
}

#[gpui_kit::test]
fn des_branches_illisibles_se_disent_et_se_retentent(cx: &mut TestAppContext) {
    let server = ready_server();
    server.answer(BRANCHES, Answer::refused(502, "upstream"));
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("branch", 1));
    app.assert_reads("Branches unavailable");
    app.assert_reads("GitHub did not answer");
    assert_eq!(app.rows()[0], "api, private, main, CI, Success 2 h ago");
    api_branches(&server);
    app.click("read-branches-again");
    assert_eq!(app.names(Role::ListItem).len(), 4);
    app.press("escape");
    assert_eq!(app.names(Role::ListItem), [] as [&str; 0]);
}

#[gpui_kit::test]
fn une_liste_de_branches_coupee_le_dit(cx: &mut TestAppContext) {
    let server = ready_server();
    let body = json!({
        "defaultBranch": "main",
        "branches": [branch("main", 1), branch("next", 2)],
        "truncated": true,
    });
    server.answer(BRANCHES, Answer::json(body));
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("branch", 1));
    app.assert_reads("Only the 2 most recent branches");
}

/// Sa ligne quitte l'écran : ce qui s'y rattachait n'a plus de place, et le clavier revient à la liste.
#[gpui_kit::test]
fn une_liste_de_branches_ouverte_se_ferme_avec_sa_ligne(cx: &mut TestAppContext) {
    let server = ready_server();
    let repos: Vec<_> = (0..200)
        .map(|id| repo(id, &format!("service-{id:03}")))
        .collect();
    list_repos(&server, "acme-cloud", &repos);
    list_branches(&server, "acme-cloud/service-001", &[branch("main", 1)]);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("branch", 1));
    assert_eq!(app.names(Role::ListItem), ["main (default)"]);
    app.scroll_rows(100);
    assert_eq!(app.names(Role::ListItem), [] as [&str; 0]);
    app.scroll_rows(-100);
    assert_eq!(app.names(Role::ListItem), [] as [&str; 0]);
    app.press("down");
    app.press("space");
    assert_eq!(app.ticked(), ["service-000"]);
}
