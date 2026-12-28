//! La dernière question avant de lancer : ce qu'elle montre, ce qu'elle demande, et rien ne part sans elle.

mod support;

use std::{sync::Arc, time::Duration};

use easyactions_desktop::{
    run_plan::{PlannedRun, RunPlan},
    run_tracker::RunTracker,
    screens::{
        confirmation::{self, Question},
        results::Results,
    },
    server_api::ServerApi,
    server_types::{DispatchTarget, SessionBodyLimits},
};
use gpui_kit::{
    App, AppContext, Entity, Role, TestAppContext, point, px, size, test::TestWindowExt,
};
use serde_json::json;
use support::{
    answers::{branch, list_branches, list_repos, list_workflows, ready_server, repo, workflow},
    app::{TestApp, list_item},
    computer::Computer,
    fake_server::FakeServer,
    launches::{
        DISPATCH, ask_to_run, dispatched, outcomes, starts, tick_api_on_release, tick_web_on_main,
    },
};

fn can_start(app: &mut TestApp) -> bool {
    let button = app.find("start").expect("the button");
    button.disabled() != Some(true)
}

#[gpui_kit::test]
fn tout_ce_qui_partira_est_montre_avant_que_rien_ne_parte(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    tick_web_on_main(&mut app);
    tick_api_on_release(&server, &mut app);
    app.click("run");
    app.assert_dialog("Run 2 pipelines?");
    let shown = [
        "web, Deploy, .github/workflows/deploy.yml, main, default branch",
        "api, CI, .github/workflows/ci.yml, release",
    ];
    assert_eq!(app.names(Role::ListItem), shown);
    assert_eq!(app.name_of("start").as_deref(), Some("Run 2 pipelines"));
    app.click("cancel");
    app.assert_no_dialog();
    assert_eq!(app.ticked(), ["api", "web"]);
    assert_eq!(starts(&server), 0);
    // Le clavier est revenu à la liste, sur la ligne qu'on venait de cocher.
    app.press("down");
    app.press("space");
    assert_eq!(app.ticked(), ["api", "docs", "web"]);
}

/// Un avertissement de trop, et on ne lit plus les autres.
#[gpui_kit::test]
fn chaque_avertissement_n_apparait_que_dans_son_cas(cx: &mut TestAppContext) {
    const WARNINGS: [&str; 4] = [
        "1 pipeline runs on a default branch, which often deploys to production.",
        "Several pipelines exist in web and none is chosen. Nothing starts there: choose one in its row.",
        "Pipelines could not be read for tools. Nothing starts there.",
        "No pipeline to run in docs.",
    ];
    let server = ready_server();
    let repos = [
        repo(1, "api"),
        repo(2, "docs"),
        repo(3, "web"),
        // Le serveur de test ne connaît pas ses pipelines.
        repo(4, "tools"),
        repo(5, "cli"),
    ];
    list_repos(&server, "acme-cloud", &repos);
    let release = workflow(51, "Release", "release.yml");
    list_workflows(&server, "acme-cloud/cli", "main", &[release]);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    tick_api_on_release(&server, &mut app);
    ask_to_run(&mut app);
    app.assert_dialog("Run 1 pipeline?");
    for warning in WARNINGS {
        app.assert_hides(warning);
    }
    app.assert_hides("to confirm");
    assert!(can_start(&mut app), "nothing to type");
    app.press("escape");
    app.click("tick-all");
    app.click("run");
    app.assert_dialog("Run 2 pipelines?");
    for warning in WARNINGS {
        app.assert_reads(warning);
    }
    app.assert_reads("Type acme-cloud to confirm");
}

#[gpui_kit::test]
fn sur_une_branche_par_defaut_il_faut_ecrire_le_nom_de_l_organisation(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("tick", 1));
    app.click("run");
    assert!(!can_start(&mut app));
    for wrong in ["acme", "Acme-Cloud", "acme-cloud "] {
        // Le champ a le clavier dès l'ouverture.
        app.press("ctrl-a");
        app.type_text(wrong);
        assert!(!can_start(&mut app), "{wrong:?}");
        app.press("enter");
        app.press("ctrl-enter");
        app.assert_dialog("Run 1 pipeline?");
        assert_eq!(starts(&server), 0, "{wrong:?}");
    }
    app.press("ctrl-a");
    app.type_text("acme-cloud");
    assert!(can_start(&mut app));
    assert_eq!(starts(&server), 0);
    app.press("enter");
    assert_eq!(starts(&server), 1);
    assert!(!app.has("start"), "the question is answered");
}

#[gpui_kit::test]
fn quand_rien_ne_peut_partir_la_question_devient_une_explication(cx: &mut TestAppContext) {
    let server = ready_server();
    let empty: Vec<_> = (1..=5).map(|id| repo(id, &format!("docs-{id}"))).collect();
    list_repos(&server, "acme-cloud", &empty);
    for id in 1..=5 {
        list_workflows(&server, &format!("acme-cloud/docs-{id}"), "main", &[]);
    }
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click("tick-all");
    app.click("run");
    app.assert_dialog("Nothing to run");
    app.assert_reads("No pipeline to run in docs-1, docs-2, docs-3 and 2 more.");
    assert!(!app.has("start"));
    assert_eq!(app.name_of("cancel").as_deref(), Some("Close"));
    app.click("cancel");
    app.assert_no_dialog();
    app.click(("tick", 4));
    app.click(("tick", 5));
    app.click("run");
    app.assert_reads("No pipeline to run in docs-1, docs-2 and docs-3.");
}

/// Le pipeline d'`api`, tel que la liste le prépare.
fn planned() -> PlannedRun {
    PlannedRun {
        target: DispatchTarget {
            owner: "acme-cloud".to_owned(),
            repo: "api".to_owned(),
            workflow_id: 11,
            r#ref: "release".to_owned(),
        },
        workflow_name: "CI".to_owned(),
        workflow_path: ".github/workflows/ci.yml".to_owned(),
        is_on_default_branch: false,
        repo_page: "https://github.com/acme-cloud/api".to_owned(),
    }
}

/// Des résultats encore vides, sans la liste qui les remplit d'ordinaire.
fn no_results(server: &FakeServer, cx: &mut App) -> Entity<Results> {
    let limits = SessionBodyLimits {
        dispatch_max_targets: 1,
        run_poll_min_seconds: 5,
        run_track_max_minutes: 60,
    };
    let api = Arc::new(ServerApi::new(server.address()));
    let tracker = cx.new(|cx| RunTracker::new(api.clone(), limits, cx));
    cx.new(|cx| Results::new(api, tracker, cx))
}

/// La barre du bas l'empêche déjà, et le serveur le refuserait : cette question-là ne se pose jamais. ÉCHEC
/// FERMÉ quand même, puisque c'est ici que part la demande.
#[gpui_kit::test]
fn au_dela_de_la_limite_rien_ne_part(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.in_window(|window, cx| {
        let results = no_results(&server, cx);
        let question = Question {
            plan: RunPlan {
                runs: vec![planned(), planned()],
                is_over_limit: true,
                ..RunPlan::default()
            },
            max_runs: 1,
        };
        confirmation::open(question, results, window, cx);
    });
    app.settle();
    app.assert_reads("One run is limited to 1 pipeline. Deselect some repositories.");
    assert!(!can_start(&mut app));
    app.click("start");
    assert_eq!(starts(&server), 0);
}

/// Le bouton éteint l'empêche déjà. ÉCHEC FERMÉ quand même, au plus près de l'envoi : le serveur a reçu le
/// premier départ, et on n'a pas encore lu sa réponse.
#[gpui_kit::test]
fn deux_departs_ne_se_croisent_jamais(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    let results = app.in_window(|_, cx| no_results(&server, cx));
    let start = |app: &mut TestApp| {
        app.in_window(|_, cx| {
            results.update(cx, |results, cx| results.start(vec![planned()], cx));
        });
    };
    start(&mut app);
    let mut is_again = false;
    app.settle_watching(|app| {
        if !is_again && starts(&server) == 1 {
            is_again = true;
            start(app);
        }
    });
    assert!(is_again, "the first one never arrived");
    assert_eq!(starts(&server), 1);
}

#[gpui_kit::test]
fn ctrl_entree_pose_la_question_depuis_la_liste_ou_la_recherche(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.press("ctrl-enter");
    app.assert_no_dialog();
    app.click(("tick", 1));
    app.press("ctrl-enter");
    app.assert_dialog("Run 1 pipeline?");
    app.press("escape");
    app.assert_no_dialog();
    app.press("ctrl-f");
    app.type_text("api");
    app.press("ctrl-enter");
    app.assert_dialog("Run 1 pipeline?");
    app.press("escape");
    // Le clavier est revenu à la recherche : on continue d'y écrire.
    app.type_text("x");
    app.assert_reads("No repository matches these filters");
}

/// Le même raccourci ouvre la question : s'il y répondait aussi, une touche tenue enfoncée lancerait tout.
#[gpui_kit::test]
fn garder_ctrl_entree_enfonce_ne_lance_rien(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    tick_api_on_release(&server, &mut app);
    for _ in 0..20 {
        app.press("ctrl-enter");
    }
    app.let_time_pass(Duration::from_secs(1));
    app.assert_dialog("Run 1 pipeline?");
    assert_eq!(starts(&server), 0);
    // Une touche Entrée partie trop vite annule, elle ne lance pas.
    app.press("enter");
    app.assert_no_dialog();
    assert_eq!(starts(&server), 0);
}

/// Une touche répétée arrive parfois avant la première image de la question : aucun bouton n'a encore le
/// clavier, et c'est la fenêtre qui la reçoit.
#[gpui_kit::test]
fn entree_ne_repond_pas_a_une_question_a_peine_ouverte(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.in_window(|window, cx| {
        let question = Question {
            plan: RunPlan {
                runs: vec![planned()],
                ..RunPlan::default()
            },
            max_runs: 1,
        };
        confirmation::open(question, no_results(&server, cx), window, cx);
        window.press("enter", cx);
    });
    app.settle();
    app.assert_dialog("Run 1 pipeline?");
    assert_eq!(starts(&server), 0);
}

/// Sept dépôts d'une organisation, à lancer sur `release` : rien à écrire, et la question remplit une petite
/// fenêtre.
fn list_seven_releases(server: &FakeServer) {
    let name = |id: u64| format!("service-{id}");
    let repos: Vec<_> = (1..=7).map(|id| repo(id, &name(id))).collect();
    list_repos(server, "acme-cloud", &repos);
    for id in 1..=7 {
        let path = format!("acme-cloud/{}", name(id));
        list_branches(server, &path, &[branch("main", 1), branch("release", 2)]);
        list_workflows(server, &path, "release", &[workflow(id, "CI", "ci.yml")]);
    }
}

/// Le bouton qui lance s'ouvre sous la souris, à la place de celui qu'on vient de presser. Le deuxième clic
/// d'un double clic, ou un clic d'impatience, répondrait à une question que personne n'a lue.
#[gpui_kit::test]
fn un_clic_de_trop_ne_repond_pas_a_la_question(cx: &mut TestAppContext) {
    let server = ready_server();
    list_seven_releases(&server);
    let small = size(px(720.), px(480.));
    let mut app = Computer::signed_in(&server).open_app_sized(&server, small, cx);
    for id in 1..=7 {
        app.click(("branch", id));
        app.click(list_item("release"));
    }
    app.click("tick-all");
    let run = app.find("run").expect("the button").bounds();
    let place = point(run.left() + px(20.), run.center().y);
    app.click_at(place, &[1]);
    app.settle();
    app.assert_dialog("Run 7 pipelines?");
    let start = app.find("start").expect("the button").bounds();
    assert!(start.contains(&place), "{start:?} is not at {place:?}");
    for rank in [2, 1] {
        app.click_at(place, &[rank]);
        app.settle();
        app.assert_dialog("Run 7 pipelines?");
        assert_eq!(starts(&server), 0, "click number {rank}");
    }
    assert!(!can_start(&mut app), "it says so");
    app.let_time_pass(Duration::from_secs(1));
    app.click_at(place, &[1]);
    app.settle();
    assert_eq!(starts(&server), 1);
}

#[gpui_kit::test]
fn le_bouton_s_allume_de_lui_meme(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    tick_api_on_release(&server, &mut app);
    app.click("run");
    let is_off = |app: &mut TestApp| {
        app.as_it_stands(|window| window.find("start").disabled() == Some(true))
    };
    app.let_time_pass(Duration::from_millis(900));
    assert!(is_off(&mut app));
    app.let_time_pass(Duration::from_millis(100));
    assert!(!is_off(&mut app));
}

/// Un double clic arrive sur la même image : le deuxième clic trouve encore le bouton.
#[gpui_kit::test]
fn appuyer_deux_fois_ne_lance_qu_une_fois(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    tick_web_on_main(&mut app);
    tick_api_on_release(&server, &mut app);
    app.click("run");
    app.type_text("acme-cloud");
    let start = app.find("start").expect("the button").bounds();
    app.click_at(start.center(), &[1, 2]);
    app.settle();
    let calls = server.calls_to(DISPATCH);
    assert_eq!(calls.len(), 1);
    let shown = json!({ "targets": [
        { "owner": "acme-cloud", "repo": "web", "workflowId": 22, "ref": "main" },
        { "owner": "acme-cloud", "repo": "api", "workflowId": 11, "ref": "release" },
    ] });
    assert_eq!(calls[0].json(), shown);
}

/// Ni une deuxième touche Entrée, ni une touche tenue enfoncée. Elle ne ferme pas non plus les résultats : on
/// ne les aurait pas vus.
#[gpui_kit::test]
fn appuyer_deux_fois_sur_entree_ne_lance_qu_une_fois(cx: &mut TestAppContext) {
    let server = ready_server();
    let started = outcomes(&[dispatched("api", 11, "main", 902)]);
    server.answer(DISPATCH, started);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.click(("tick", 1));
    app.click("run");
    app.type_text("acme-cloud");
    for _ in 0..5 {
        app.press_only("enter");
    }
    app.settle();
    assert_eq!(starts(&server), 1);
    app.assert_dialog("1 pipeline running");
    app.press("escape");
    app.assert_no_dialog();
}
