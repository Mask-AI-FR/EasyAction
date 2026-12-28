//! Le suivi des exécutions lancées, devant un vrai serveur local et avec une heure que le test avance.

mod support;

use easyactions_desktop::{server_api::Gate, server_types::DispatchTarget};
use gpui_kit::TestAppContext;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use support::{
    fake_server::Answer,
    following::{Following, path_of, started},
    launches::runs,
};

/// L'horloge de cet ordinateur n'est pas celle de GitHub.
const MARGIN: SignedDuration = SignedDuration::from_mins(10);

/// L'heure demandée par un relevé (`since`).
fn since_in(route: &str) -> Timestamp {
    let (_, written) = route.split_once("since=").expect("a start time");
    written
        .replace("%3A", ":")
        .parse()
        .expect("ISO 8601 with Z")
}

#[gpui_kit::test]
fn un_releve_fait_une_requete_par_depot(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    following.lists("web", &[(11, "in_progress", None), (12, "queued", None)]);
    following.lists("api", &[]);
    let started_at = following.now();
    following.start(json!([
        started("web", 11),
        started("api", 21),
        started("web", 12)
    ]));
    assert_eq!(following.labels(), ["Dispatched"; 3]);
    following.wait(4);
    assert!(following.checks().is_empty(), "before the minimum");
    following.wait(1);
    let checks = following.checks();
    assert_eq!(checks.len(), 2, "{checks:?}");
    assert!(checks[0].starts_with(&format!("{}?ids=11%2C12&since=", path_of("web"))));
    assert!(checks[1].starts_with(&format!("{}?ids=21&since=", path_of("api"))));
    // GitHub n'a pas encore listé celle de `api` : elle reste « Dispatched ».
    assert_eq!(following.labels(), ["In progress", "Dispatched", "Queued"]);
    assert_eq!(since_in(&checks[0]), started_at - MARGIN);
    following.wait(5);
    assert_eq!(following.checks().len(), 2);
}

#[gpui_kit::test]
fn le_suivi_finit_avec_les_executions(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    following.lists("web", &[(11, "completed", Some("success"))]);
    following.lists("api", &[(21, "in_progress", None)]);
    following.start(json!([started("web", 11), started("api", 21)]));
    following.wait(5);
    assert_eq!(following.labels(), ["Success", "In progress"]);
    following.checks();
    following.lists("api", &[(21, "completed", Some("failure"))]);
    following.wait(5);
    // Une exécution finie n'est plus demandée.
    assert_eq!(following.checks().len(), 1);
    assert_eq!(following.labels(), ["Success", "Failed"]);
    following.wait(600);
    following.look_again();
    assert!(following.checks().is_empty(), "nothing left to follow");
}

/// Une coupure de quarante secondes ne laisse pas « état inconnu » pour de bon.
#[gpui_kit::test]
fn apres_trois_releves_manques_on_regarde_encore(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    following.lists("web", &[(11, "in_progress", None)]);
    following.start(json!([started("web", 11)]));
    following.wait(5);
    following.misses("web");
    // Après un échec, l'attente double.
    for seconds in [5, 10] {
        following.assert_next_check(seconds);
        assert_eq!(following.labels(), ["In progress"]);
    }
    // Trois échecs de suite : plus rien n'est supposé.
    following.assert_next_check(20);
    assert_eq!(following.labels(), ["Status unknown"]);
    for minutes in [1, 2, 4, 8] {
        following.assert_next_check(minutes * 60);
    }
    assert_eq!(following.labels(), ["Status unknown"]);
    following.lists("web", &[(11, "in_progress", None)]);
    following.assert_next_check(10 * 60);
    assert_eq!(following.labels(), ["In progress"]);
    following.assert_next_check(5);
}

#[gpui_kit::test]
fn un_releve_reussi_remet_les_echecs_a_zero(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    let route = path_of("web");
    following.lists("web", &[(11, "in_progress", None)]);
    following.start(json!([started("web", 11)]));
    for _ in 0..2 {
        for _ in 0..2 {
            let missed = Answer::refused(502, "upstream");
            following.server.answer_once(&route, missed);
        }
        for seconds in [5, 10, 20] {
            following.assert_next_check(seconds);
        }
    }
    assert_eq!(following.labels(), ["In progress"]);
}

/// Chaque organisation a ses règles : l'une peut se fermer pendant que l'autre répond.
#[gpui_kit::test]
fn un_depot_muet_n_emporte_pas_les_autres(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    following.lists("api", &[(21, "in_progress", None)]);
    following.misses("web");
    following.lists("docs", &[(31, "in_progress", None)]);
    following.start(json!([
        started("api", 21),
        started("web", 11),
        started("docs", 31)
    ]));
    for seconds in [5, 10, 20] {
        following.wait(seconds);
    }
    let (running, unknown) = ("In progress", "Status unknown");
    assert_eq!(following.labels(), [running, unknown, running]);
    following.lists("docs", &[(31, "completed", Some("success"))]);
    following.wait(60);
    assert_eq!(following.labels(), [running, unknown, "Success"]);
}

/// Passé la durée que l'administrateur a fixée, rien n'est supposé : une réponse le confirme, ou non.
#[gpui_kit::test]
fn passe_la_duree_maximale_le_suivi_ralentit(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    following.lists("web", &[(11, "in_progress", None)]);
    following.start(json!([started("web", 11), started("web", 12)]));
    following.live(59);
    assert_eq!(following.labels(), ["In progress", "Dispatched"]);
    following.live(1);
    assert_eq!(following.labels(), ["In progress", "Status unknown"]);
    following.assert_next_check(60);
    let (success, failure) = (Some("success"), Some("failure"));
    following.lists(
        "web",
        &[(11, "completed", success), (12, "completed", failure)],
    );
    following.assert_next_check(60);
    assert_eq!(following.labels(), ["Success", "Failed"]);
    following.wait(600);
    assert!(following.checks().is_empty(), "nothing left to follow");
}

#[gpui_kit::test]
fn un_nouveau_lancement_prolonge_le_suivi(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    following.lists("web", &[(11, "in_progress", None)]);
    following.lists("api", &[(21, "in_progress", None)]);
    following.start(json!([started("web", 11)]));
    following.live(50);
    following.start(json!([started("api", 21)]));
    following.live(50);
    following.assert_next_check(5);
}

#[gpui_kit::test]
fn ce_qu_on_redemande_n_attend_pas_son_tour(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    following.misses("web");
    following.start(json!([started("web", 11)]));
    for seconds in [5, 10, 20, 60] {
        following.wait(seconds);
    }
    following.checks();
    following.look_again();
    assert_eq!(following.checks().len(), 1);
    // Le réseau revient peut-être à peine : on insiste comme au début.
    following.lists("web", &[(11, "in_progress", None)]);
    following.assert_next_check(10);
    assert_eq!(following.labels(), ["In progress"]);
}

/// La liste lit les mêmes exécutions que le suivi : elles n'ont qu'un état.
#[gpui_kit::test]
fn ce_que_la_liste_apprend_compte_aussi(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    following.start(json!([started("web", 11)]));
    following.learns(&[(11, "completed", Some("failure")), (99, "queued", None)]);
    assert_eq!(following.labels(), ["Failed"]);
    following.wait(600);
    assert!(following.checks().is_empty(), "nothing left to follow");
}

/// Elle garde son numéro, et la date de son premier départ.
#[gpui_kit::test]
fn relancee_sur_github_une_execution_se_suit_de_nouveau(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    let first_start = following.now();
    following.start(json!([started("web", 11)]));
    following.learns(&[(11, "completed", Some("failure"))]);
    following.wait(1200);
    following.learns(&[(11, "queued", None)]);
    following.lists("web", &[(11, "completed", Some("success"))]);
    following.wait(5);
    assert_eq!(following.labels(), ["Success"]);
    assert_eq!(since_in(&following.checks()[0]), first_start - MARGIN);
}

/// Il n'en rend que cent à la fois, les plus récentes d'abord.
#[gpui_kit::test]
fn github_cherche_depuis_la_plus_ancienne_encore_en_cours(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    let searches = |following: &mut Following| -> Vec<Timestamp> {
        following.checks();
        following.wait(5);
        let checks = following.checks();
        checks.iter().map(|route| since_in(route)).collect()
    };
    let (first, second) = ((11, "in_progress", None), (12, "in_progress", None));
    following.lists("web", &[first, second]);
    following.lists("api", &[(21, "in_progress", None)]);
    let first_start = following.now() - MARGIN;
    following.start(json!([started("web", 11)]));
    following.wait(600);
    let second_start = following.now() - MARGIN;
    following.start(json!([started("web", 12), started("api", 21)]));
    assert_eq!(searches(&mut following), [first_start, second_start]);
    following.lists("web", &[(11, "completed", Some("success")), second]);
    searches(&mut following);
    assert_eq!(searches(&mut following), [second_start; 2]);
}

#[gpui_kit::test]
fn une_session_finie_met_le_suivi_en_pause(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    following
        .server
        .answer(&path_of("web"), Answer::refused(401, "unauthorized"));
    following.lists("api", &[(21, "in_progress", None)]);
    following.start(json!([started("web", 11), started("api", 21)]));
    following.wait(5);
    assert_eq!(following.gates.take(), [Gate::SignIn]);
    // Le reste du relevé est abandonné : chaque appel serait refusé de la même façon.
    assert_eq!(following.checks().len(), 1);
    following.wait(600);
    following.look_again();
    assert!(following.checks().is_empty(), "paused");
    assert_eq!(following.labels(), ["Dispatched"; 2]);
    following.lists("web", &[(11, "completed", Some("success"))]);
    following.resume();
    // De retour, on regarde tout de suite.
    assert_eq!(following.labels(), ["Success", "In progress"]);
}

/// La réponse d'un lancement peut arriver alors que la session vient de finir.
#[gpui_kit::test]
fn ce_qui_part_pendant_la_pause_attend_la_reprise(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    let queued = runs(&[(11, "queued", None)]);
    following.server.answer(&path_of("web"), queued);
    following
        .tracker
        .update(following.cx, |tracker, _| tracker.pause());
    following.start(json!([started("web", 11)]));
    following.wait(600);
    assert!(following.checks().is_empty(), "paused");
    assert_eq!(following.labels(), ["Dispatched"]);
    following.resume();
    assert_eq!(following.labels(), ["Queued"]);
}

#[gpui_kit::test]
fn ce_qui_n_a_pas_de_numero_n_est_pas_suivi(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    let mut unnumbered = started("web", 11);
    unnumbered["runId"] = Value::Null;
    let refused = json!({ "status": "rejected", "target": started("api", 1)["target"], "code": "missing_inputs" });
    following.start(json!([unnumbered, refused]));
    following.wait(600);
    assert!(following.checks().is_empty());
}

#[gpui_kit::test]
fn une_ligne_montre_la_plus_recente_de_ses_executions(cx: &mut TestAppContext) {
    let mut following = Following::new(cx);
    following.start(json!([
        started("web", 12),
        started("web", 11),
        started("api", 21)
    ]));
    let mut elsewhere = started("web", 99);
    elsewhere["target"]["ref"] = json!("release");
    following.start(json!([elsewhere]));
    following.tracker.read_with(following.cx, |tracker, _| {
        let target = &tracker.run(11).expect("a followed run").target;
        assert_eq!(tracker.latest_for(target).map(|run| run.run_id), Some(12));
        let never_started = DispatchTarget {
            workflow_id: 8,
            ..target.clone()
        };
        assert!(tracker.latest_for(&never_started).is_none());
    });
}
