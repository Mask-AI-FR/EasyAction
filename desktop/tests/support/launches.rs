//! Ce que les tests lancent, et ce que le serveur en dit. Rien ne part vers GitHub : c'est le serveur de
//! test qui répond.

use std::time::Duration;

use serde_json::{Value, json};

use super::{
    answers::{SESSION, api_branches, list_workflows, session, with, workflow},
    app::{TestApp, list_item, menu_item},
    fake_server::{Answer, FakeServer},
};

pub const DISPATCH: &str = "POST /api/dispatches";
/// Le temps entre deux relevés (`runPollMinSeconds`).
pub const POLL: Duration = Duration::from_secs(5);

/// Combien de lancements le serveur a reçus.
pub fn starts(server: &FakeServer) -> usize {
    server.calls_to(DISPATCH).len()
}

/// Coche `api`, sur une autre branche que celle par défaut : rien à écrire pour la lancer.
pub fn tick_api_on_release(server: &FakeServer, app: &mut TestApp) {
    api_branches(server);
    let ci = workflow(11, "CI", "ci.yml");
    list_workflows(server, "acme-cloud/api", "release", &[ci]);
    app.click(("branch", 1));
    app.click(list_item("release"));
    app.click(("tick", 1));
}

/// Coche `web`, sur sa branche par défaut, avec son pipeline `Deploy`.
pub fn tick_web_on_main(app: &mut TestApp) {
    app.click(("pipeline", 3));
    app.click(menu_item("Deploy, deploy.yml"));
    app.click(("tick", 3));
}

/// Demande à lancer ce qui est coché, et laisse le temps de voir la question : sans nom à écrire, son bouton
/// l'attend.
pub fn ask_to_run(app: &mut TestApp) {
    app.click("run");
    app.let_time_pass(Duration::from_secs(1));
}

/// Lance `api` sur `release`, et laisse les résultats à l'écran.
pub fn launch_api(server: &FakeServer, app: &mut TestApp, answer: Answer) {
    server.answer(DISPATCH, answer);
    tick_api_on_release(server, app);
    ask_to_run(app);
    app.click("start");
}

/// Lance `web` sur `main` (exécution 901) et `api` sur `release` (902), et laisse les résultats à l'écran.
pub fn launch_both(server: &FakeServer, app: &mut TestApp) {
    let both = [
        dispatched("web", 22, "main", 901),
        dispatched("api", 11, "release", 902),
    ];
    launch_web_and_api(server, app, outcomes(&both));
}

/// Les mêmes, et voici ce que le serveur en dit.
pub fn launch_web_and_api(server: &FakeServer, app: &mut TestApp, answer: Answer) {
    server.answer(DISPATCH, answer);
    tick_web_on_main(app);
    tick_api_on_release(server, app);
    app.click("run");
    app.type_text("acme-cloud");
    app.click("start");
}

/// L'issue d'un pipeline d'`acme-cloud` : son `status`, et ce qui va avec.
pub fn outcome(repo: &str, workflow_id: u64, branch: &str, detail: Value) -> Value {
    let target = json!({
        "owner": "acme-cloud",
        "repo": repo,
        "workflowId": workflow_id,
        "ref": branch,
    });
    with(json!({ "target": target }), detail)
}

pub fn dispatched(repo: &str, workflow_id: u64, branch: &str, run_id: u64) -> Value {
    let page = format!("https://github.com/acme-cloud/{repo}/actions/runs/{run_id}");
    let detail = json!({ "status": "dispatched", "runId": run_id, "htmlUrl": page });
    outcome(repo, workflow_id, branch, detail)
}

/// La réponse du serveur à un lancement.
pub fn outcomes(outcomes: &[Value]) -> Answer {
    Answer::json(json!({ "outcomes": outcomes }))
}

/// La route des relevés d'un dépôt d'`acme-cloud`.
pub fn runs_of(repo: &str) -> String {
    format!("GET /api/repos/acme-cloud/{repo}/runs")
}

/// L'état de ces exécutions, tel que le serveur le relève : numéro, état, conclusion.
pub fn runs(states: &[(u64, &str, Option<&str>)]) -> Answer {
    Answer::json(json!({ "runs": run_states(states) }))
}

pub fn run_states(states: &[(u64, &str, Option<&str>)]) -> Value {
    let runs = states.iter().map(|(id, status, conclusion)| {
        json!({
            "id": id, "workflowId": 7, "branch": "main", "event": "workflow_dispatch",
            "status": status, "conclusion": conclusion,
            "htmlUrl": format!("https://github.example/runs/{id}"),
            "createdAt": "2026-12-27T10:00:00Z", "startedAt": null,
            "updatedAt": "2026-12-27T10:00:00Z",
        })
    });
    runs.collect()
}

/// Le serveur a fermé la session : tout ce qu'on lui demande est refusé.
pub fn end_session(server: &FakeServer, route: &str) {
    for route in [route, SESSION] {
        server.answer(route, Answer::refused(401, "unauthorized"));
    }
}

pub fn sign_in_again(login: &str, server: &FakeServer, app: &mut TestApp) {
    app.assert_reads("Your session has ended. Please sign in again.");
    app.click("sign-in");
    server.answer(SESSION, Answer::json(session(login, "verified")));
    app.come_back_from_browser("code=one-time");
}
