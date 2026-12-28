//! Chercher, filtrer et trier les dépôts, et la place que la liste prend dans la fenêtre.

mod support;

use gpui_kit::{TestAppContext, px, size};
use serde_json::{Value, json};
use support::{
    answers::{after_run, ago, list_repos, list_workflows, ready_server, repo, with, workflow},
    app::{Target, menu_item, org},
    computer::Computer,
    fake_server::FakeServer,
};

/// Cinq dépôts, du plus récent au plus ancien.
fn varied_repos(server: &FakeServer) {
    let varied = |id: u64, name: &str, changes: Value| {
        let pushed = json!({ "pushedAt": ago(id as i64 * 60) });
        with(with(repo(id, name), pushed), changes)
    };
    let repos = [
        varied(1, "web", json!({ "language": "TypeScript" })),
        varied(
            2,
            "api",
            json!({ "description": "Payments for the web shop" }),
        ),
        varied(
            3,
            "docs",
            json!({ "visibility": "public", "language": null }),
        ),
        varied(4, "old-web", json!({ "archived": true })),
        varied(5, "tools", json!({ "visibility": "internal" })),
    ];
    list_repos(server, "acme-cloud", &repos);
}

#[gpui_kit::test]
fn chercher_puis_passer_a_la_premiere_ligne_au_clavier(cx: &mut TestAppContext) {
    let server = ready_server();
    varied_repos(&server);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.assert_reads("Repositories\n4");
    app.press("ctrl-f");
    app.type_text(" Web");
    assert_eq!(app.repo_names(), ["web", "api"], "names and descriptions");
    app.assert_reads("Repositories\n2 of 4");
    app.press("enter");
    app.press("space");
    assert_eq!(app.ticked(), ["web"]);
    app.press("ctrl-f");
    app.type_text("nothing like this");
    app.assert_reads("No repository matches these filters");
    app.press("escape");
    assert_eq!(app.repo_names(), ["web", "api", "docs", "tools"]);
    app.type_text("web");
    // Le texte d'avant est sélectionné : on tape par-dessus.
    app.press("ctrl-f");
    app.type_text("docs");
    assert_eq!(app.repo_names(), ["docs"]);
}

#[gpui_kit::test]
fn les_filtres_se_cumulent_et_le_bouton_les_compte(cx: &mut TestAppContext) {
    let server = ready_server();
    varied_repos(&server);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    assert_eq!(app.name_of("filters").as_deref(), Some("Filters"));
    app.click("filters");
    app.click(menu_item("Private"));
    assert_eq!(app.repo_names(), ["web", "api"]);
    assert_eq!(app.name_of("filters").as_deref(), Some("1 filter"));
    app.click("filters");
    let private = app.find(menu_item("Private")).expect("an item");
    assert_eq!(private.checked(), Some(true));
    app.click(menu_item("Show archived"));
    assert_eq!(app.repo_names(), ["web", "api", "old-web"]);
    app.assert_reads("Repositories\n3 of 5");
    app.click("filters");
    app.click(menu_item("Language"));
    app.click(menu_item("TypeScript"));
    assert_eq!(app.repo_names(), ["web"]);
    assert_eq!(app.name_of("filters").as_deref(), Some("3 filters"));
    app.click("filters");
    app.click(menu_item("Internal"));
    app.assert_reads("No repository matches these filters");
    app.assert_reads("Change the search or the filters to see more repositories.");
    app.click("clear-filters");
    assert_eq!(app.repo_names(), ["web", "api", "docs", "tools"]);
    assert_eq!(app.name_of("filters").as_deref(), Some("Filters"));
}

#[gpui_kit::test]
fn trier_par_nom_ou_par_date(cx: &mut TestAppContext) {
    let server = ready_server();
    varied_repos(&server);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    assert_eq!(app.name_of("sort").as_deref(), Some("Sort: Last push"));
    app.click("sort");
    app.click(menu_item("Name"));
    assert_eq!(app.repo_names(), ["api", "docs", "tools", "web"]);
    assert_eq!(app.name_of("sort").as_deref(), Some("Sort: Name"));
    // L'ordre n'est pas un filtre : les effacer ne le change pas.
    app.press("ctrl-f");
    app.type_text("nothing like this");
    app.click("clear-filters");
    assert_eq!(app.repo_names(), ["api", "docs", "tools", "web"]);
    app.click("sort");
    app.click(menu_item("Last push"));
    assert_eq!(app.repo_names(), ["web", "api", "docs", "tools"]);
}

/// Sinon les premiers résultats, les plus proches de ce qu'on cherche, resteraient hors de l'écran.
#[gpui_kit::test]
fn chercher_revient_en_haut_de_la_liste(cx: &mut TestAppContext) {
    let server = ready_server();
    let repos: Vec<_> = (0..200)
        .map(|id| repo(id, &format!("service-{id:03}")))
        .collect();
    list_repos(&server, "acme-cloud", &repos);
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.scroll_rows(100);
    assert_eq!(app.repo_names()[0], "service-100");
    app.press("ctrl-f");
    app.type_text("service");
    app.assert_reads("Repositories\n200");
    assert_eq!(app.repo_names()[0], "service-000");
}

/// Une autre organisation a d'autres dépôts et d'autres langages : ni la recherche ni les filtres de la
/// première n'y ont de sens.
#[gpui_kit::test]
fn changer_d_organisation_remet_les_filtres_a_zero(cx: &mut TestAppContext) {
    let server = ready_server();
    let mut app = Computer::signed_in(&server).open_app(&server, cx);
    app.press("ctrl-f");
    app.type_text("api");
    app.click("filters");
    app.click(menu_item("Private"));
    app.click(org("octo-labs"));
    assert_eq!(app.repo_names(), ["tools"]);
    assert_eq!(app.name_of("filters").as_deref(), Some("Filters"));
    app.click(org("acme-cloud"));
    assert_eq!(app.repo_names(), ["api", "docs", "web"]);
}

// ---- La place ----

/// De chaque côté de la fenêtre, quand l'application dessine son cadre : l'ombre, puis un trait.
const FRAME: f32 = 21.;

/// De la plus petite fenêtre à la plus grande : tout tient, dans l'ordre, sans se chevaucher.
#[gpui_kit::test]
fn a_toute_taille_la_derniere_execution_reste_visible(cx: &mut TestAppContext) {
    let sizes = [(720., 0.), (940., 0.), (1180., 0.), (2200., 0.)];
    for (width, frame) in sizes.into_iter().chain([(720., FRAME), (1180., FRAME)]) {
        let server = ready_server();
        let long = repo(1, "a-repository-with-quite-a-long-name-to-show");
        let waiting = after_run(
            workflow(1, "Build, test and publish", "ci.yml"),
            "waiting",
            None,
            120,
        );
        list_repos(&server, "acme-cloud", &[long]);
        let name = "acme-cloud/a-repository-with-quite-a-long-name-to-show";
        list_workflows(&server, name, "main", &[waiting]);
        let window = size(px(width), px(480.));
        let mut app = Computer::signed_in(&server).open_app_sized(&server, window, cx);
        if frame > 0. {
            app.draw_own_frame();
        }
        app.click(("tick", 1));
        for line in [
            &["search", "filters", "sort", "refresh"].map(|id| id.into()) as &[Target],
            &["tick", "repo", "branch", "pipeline", "run"].map(|part| (part, 1).into()),
            &["clear", "run"].map(|id| id.into()),
        ] {
            let mut end = px(208. + frame);
            for part in line {
                let found = app.find(part.clone());
                let place = found.expect("on screen").bounds();
                assert!(place.left() >= end, "{part:?} at {width}: {place:?}");
                end = place.right();
            }
            let edge = px(width - frame);
            assert!(end <= edge, "{line:?} ends at {end:?}, after {edge:?}");
        }
    }
}
