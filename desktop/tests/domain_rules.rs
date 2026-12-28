//! Les règles partagées avec le site. `domain_examples.json` vient de `scripts/desktopTypes.ts`, qui
//! exécute le vrai code de `domain/` : une règle changée d'un côté seulement fait échouer ces tests.

use std::{collections::HashMap, slice, time::Duration};

use easyactions_desktop::{
    run_plan::{CheckState, RepoKey, RunPlan, Selection, Ticked, plan_runs},
    run_tracker::{TrackingState, is_finished, keeps_tracking, next_check_seconds, run_view},
    screens::repositories::query::{RepoQuery, RepoSort, languages_of, query_repos},
    server_types::{RepoSummary, RepoVisibility, RunSummary, WorkflowSummary},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

fn examples(name: &str) -> Vec<Value> {
    let all: Value = serde_json::from_str(include_str!("domain_examples.json")).unwrap();
    let examples = all[name].as_array().expect("examples").clone();
    assert!(!examples.is_empty(), "no example of {name}");
    examples
}

fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|error| panic!("{error}: {value}"))
}

fn run(status: &str, conclusion: Value) -> RunSummary {
    read(&json!({
        "id": 1, "workflowId": 2, "branch": "main", "event": "workflow_dispatch",
        "status": status, "conclusion": conclusion, "htmlUrl": "https://github.example/runs/1",
        "createdAt": "2026-12-27T10:00:00Z", "startedAt": null, "updatedAt": "2026-12-27T10:00:00Z",
    }))
}

#[test]
fn chaque_etat_d_execution_se_dit_comme_sur_le_site() {
    for example in examples("signals") {
        let run = example["status"]
            .as_str()
            .map(|status| run(status, example["conclusion"].clone()));
        let view = run_view(run.as_ref());
        let signal = format!("{:?}", view.signal).to_lowercase();
        assert_eq!(
            json!([signal, view.label]),
            json!([example["signal"], example["label"]])
        );
        let is_finished = run.is_some_and(|run| is_finished(&run));
        assert_eq!(json!(is_finished), example["finished"], "{example}");
    }
}

#[test]
fn un_etat_que_cette_version_ne_connait_pas_n_est_jamais_un_succes() {
    let newer = run("paused_by_policy", Value::Null);
    assert_eq!(run_view(Some(&newer)).label, "Status unknown");
    assert!(!is_finished(&newer));
    let newer = run("completed", json!("partial_success"));
    assert_eq!(run_view(Some(&newer)).label, "Status unknown");
    assert!(is_finished(&newer));
}

#[test]
fn le_rythme_des_releves_est_celui_du_site() {
    for example in examples("polling") {
        let number = |name: &str| example[name].as_u64().expect("a number");
        let failures = number("failures") as u32;
        let seconds = next_check_seconds(number("minSeconds"), number("repos") as usize, failures);
        assert_eq!(seconds, number("seconds"), "{example}");
    }
}

#[test]
fn le_suivi_s_arrete_quand_celui_du_site_s_arrete() {
    for example in examples("tracking") {
        let number = |name: &str| example[name].as_u64().expect("a number");
        let state = TrackingState {
            elapsed: Duration::from_millis(number("now") - number("startedAt")),
            max_minutes: number("maxMinutes"),
            unfinished: number("unfinished") as usize,
            failures: number("consecutiveFailures") as u32,
        };
        assert_eq!(json!(keeps_tracking(&state)), example["keep"], "{example}");
    }
}

#[test]
fn ce_qui_part_est_ce_qui_partirait_du_site() {
    for example in examples("plans") {
        let mut known: HashMap<RepoKey, Option<Vec<WorkflowSummary>>> = HashMap::new();
        let mut remembered = HashMap::new();
        let mut ticked = Vec::new();
        for row in example["ticked"].as_array().expect("rows") {
            let repo = RepoKey {
                owner: read(&example["owner"]),
                name: read(&row["name"]),
            };
            known.insert(repo.clone(), read(&row["workflows"]));
            remembered.insert(repo.clone(), read::<Option<u64>>(&row["remembered"]));
            ticked.push(Ticked {
                repo,
                default_branch: read(&example["defaultBranch"]),
                branch: read(&row["branch"]),
                page: String::new(),
            });
        }
        let plan = plan_runs(
            &ticked,
            |ticked| known[&ticked.repo].as_deref(),
            |repo| remembered[repo],
            read(&example["maxTargets"]),
        );
        assert_eq!(as_the_website(&plan), example["plan"]);
    }
}

/// Le plan dans la forme du site. Ici, un dépôt ne lance jamais qu'un pipeline : `reposWithSeveral`
/// reste vide.
fn as_the_website(plan: &RunPlan) -> Value {
    let names = |repos: &[RepoKey]| json!(repos.iter().map(RepoKey::to_string).collect::<Vec<_>>());
    let items = plan.runs.iter().map(|run| {
        json!({
            "owner": run.target.owner, "repo": run.target.repo,
            "workflowId": run.target.workflow_id, "ref": run.target.r#ref,
            "workflowName": run.workflow_name, "workflowPath": run.workflow_path,
            "isDefaultBranch": run.is_on_default_branch,
        })
    });
    json!({
        "items": items.collect::<Vec<_>>(),
        "defaultBranchCount": plan.default_branch_count(),
        "reposWithSeveral": [],
        "emptyRepos": names(&plan.empty),
        "unchosenRepos": names(&plan.unchosen),
        "unreadableRepos": names(&plan.unreadable),
        "overLimit": plan.is_over_limit,
    })
}

#[test]
fn chercher_filtrer_et_trier_donnent_la_liste_du_site() {
    let repos: Vec<RepoSummary> = examples("repos").iter().map(read).collect();
    for example in examples("queries") {
        let text = |name: &str| read::<String>(&example[name]);
        let query = RepoQuery {
            search: text("search"),
            visibility: Some(text("visibility"))
                .filter(|wanted| wanted != "all")
                .map(|wanted| read::<RepoVisibility>(&json!(wanted))),
            language: Some(text("language")).filter(|wanted| !wanted.is_empty()),
            shows_archived: read(&example["showArchived"]),
            sort: match text("sort").as_str() {
                "name" => RepoSort::Name,
                _ => RepoSort::Pushed,
            },
        };
        let found = query_repos(&repos, &query);
        let names: Vec<_> = found.iter().map(|&place| &repos[place].name).collect();
        assert_eq!(json!(names), example["names"], "{example}");
    }
}

#[test]
fn les_langages_du_filtre_sont_ceux_du_site() {
    let repos: Vec<RepoSummary> = examples("repos").iter().map(read).collect();
    assert_eq!(json!(languages_of(&repos)), json!(examples("languages")));
}

fn repo(name: &str) -> RepoKey {
    RepoKey {
        owner: "octo-org".to_owned(),
        name: name.to_owned(),
    }
}

#[test]
fn les_cases_gardent_l_ordre_ou_elles_ont_ete_cochees() {
    let [a, b, c] = ["a", "b", "c"].map(repo);
    let mut selection = Selection::default();
    selection.toggle(&c);
    selection.toggle(&a);
    assert_eq!(selection.repos(), [c.clone(), a.clone()]);
    selection.toggle(&c);
    assert_eq!(selection.repos(), slice::from_ref(&a));
    // Tout cocher n'ajoute que ce qui manque, sans déplacer ce qui y était.
    selection.set_all([&c, &a, &b], true);
    assert_eq!(selection.repos(), [a.clone(), c.clone(), b.clone()]);
    selection.set_all([&a, &b], false);
    assert_eq!(selection.repos(), [c]);
}

#[test]
fn la_case_de_l_en_tete_dit_rien_une_partie_ou_tout() {
    let [a, b] = ["a", "b"].map(repo);
    let mut selection = Selection::default();
    assert_eq!(selection.state_of([&a, &b]), CheckState::Nothing);
    selection.toggle(&a);
    assert_eq!(selection.state_of([&a, &b]), CheckState::Some);
    selection.toggle(&b);
    assert_eq!(selection.state_of([&a, &b]), CheckState::All);
    // Une liste vide n'a rien à cocher.
    assert_eq!(selection.state_of([]), CheckState::Nothing);
}
