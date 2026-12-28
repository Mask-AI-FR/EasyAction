//! Les réponses du serveur que les tests d'écran emploient, dans la forme de `domain/*.ts`.

use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use super::fake_server::{Answer, FakeServer};

pub const SESSION: &str = "GET /api/session";
pub const ORGS: &str = "GET /api/orgs";
pub const CLAIM: &str = "POST /auth/desktop/session";
pub const VERIFY: &str = "POST /api/account/two-factor/verify";
pub const SIGN_OUT: &str = "POST /auth/logout";

/// `second_factor` : `setup`, `verify` ou `verified`.
pub fn session(login: &str, second_factor: &str) -> Value {
    session_of(login, "member", second_factor)
}

pub fn session_of(login: &str, role: &str, second_factor: &str) -> Value {
    json!({
        "user": { "login": login, "avatarUrl": "https://avatars.example.com/u/1", "role": role },
        "secondFactor": second_factor,
        "expiresAt": "2027-01-03T10:00:00.000Z",
        "limits": { "dispatchMaxTargets": 50, "runPollMinSeconds": 5, "runTrackMaxMinutes": 60 },
    })
}

pub fn orgs(logins: &[&str]) -> Value {
    let orgs: Vec<_> = logins
        .iter()
        .map(|login| {
            json!({
                "login": login,
                "avatarUrl": "https://avatars.example.com/u/2",
                "repositorySelection": "all",
            })
        })
        .collect();
    json!({ "orgs": orgs, "installUrl": "https://github.com/apps/example/installations/new" })
}

/// L'heure à laquelle commence chaque test, par l'horloge de gpui.
const START: &str = "2025-07-01T23:59:58Z";

/// Un instant passé, vu du début du test.
pub fn ago(minutes: i64) -> String {
    let start: Timestamp = START.parse().expect("a date");
    (start - SignedDuration::from_mins(minutes)).to_string()
}

/// `value` avec ces champs-là à la place des siens.
pub fn with(mut value: Value, changes: Value) -> Value {
    let fields = value.as_object_mut().expect("an object");
    fields.extend(changes.as_object().expect("an object").clone());
    value
}

/// Un dépôt privé d'`acme-cloud`, modifié il y a une heure.
pub fn repo(id: u64, name: &str) -> Value {
    json!({
        "id": id,
        "owner": "acme-cloud",
        "name": name,
        "fullName": format!("acme-cloud/{name}"),
        "description": null,
        "visibility": "private",
        "archived": false,
        "language": "Rust",
        "defaultBranch": "main",
        "pushedAt": ago(60),
        "htmlUrl": format!("https://github.com/acme-cloud/{name}"),
    })
}

/// Un pipeline actif qui n'a jamais tourné.
pub fn workflow(id: u64, name: &str, file: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "path": format!(".github/workflows/{file}"),
        "state": "active",
        "htmlUrl": format!("https://github.com/acme-cloud/repo/actions/workflows/{file}"),
        "latestRun": null,
    })
}

/// Le même pipeline, dont la dernière exécution a démarré il y a tant de minutes.
pub fn after_run(workflow: Value, status: &str, conclusion: Option<&str>, minutes: i64) -> Value {
    let id = workflow["id"].as_u64().expect("an id");
    let run = json!({
        "id": id * 100,
        "workflowId": id,
        "branch": "main",
        "event": "push",
        "status": status,
        "conclusion": conclusion,
        "htmlUrl": format!("https://github.com/acme-cloud/repo/actions/runs/{}", id * 100),
        "createdAt": ago(minutes + 90),
        "startedAt": ago(minutes),
        "updatedAt": ago(minutes / 2),
    });
    with(workflow, json!({ "latestRun": run }))
}

pub fn branch(name: &str, days_old: i64) -> Value {
    json!({
        "name": name,
        "committedAt": ago(days_old * 24 * 60),
        "active": days_old < 90,
    })
}

pub fn list_repos(server: &FakeServer, org: &str, repos: &[Value]) {
    let count = repos.len();
    let body = json!({ "org": org, "totalCount": count, "truncated": false, "repos": repos });
    server.answer(&format!("GET /api/orgs/{org}/repos"), Answer::json(body));
}

/// Les pipelines d'un dépôt (`acme-cloud/api`), vus de cette branche.
pub fn list_workflows(server: &FakeServer, repo: &str, branch: &str, workflows: &[Value]) {
    let body = json!({ "branch": branch, "workflows": workflows });
    let question = branch.replace('/', "%2F");
    let route = format!("GET /api/repos/{repo}/workflows?branch={question}");
    server.answer(&route, Answer::json(body));
}

/// `main` d'abord, comme le serveur.
pub fn list_branches(server: &FakeServer, repo: &str, branches: &[Value]) {
    let body = json!({ "defaultBranch": "main", "branches": branches, "truncated": false });
    server.answer(
        &format!("GET /api/repos/{repo}/branches"),
        Answer::json(body),
    );
}

/// Quatre branches d'`api` : celle par défaut, deux récentes et une ancienne.
pub fn api_branches(server: &FakeServer) {
    let branches = [
        branch("main", 1),
        branch("feature/login", 2),
        branch("release", 30),
        branch("OPS-12-cleanup", 400),
    ];
    list_branches(server, "acme-cloud/api", &branches);
}

/// Pose le cookie de session que l'application doit garder.
pub fn with_cookie(answer: Answer, value: &str) -> Answer {
    let cookie = format!("pipliner_session={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age=28800");
    answer.with_header("Set-Cookie", &cookie)
}

/// Un serveur prêt, où `octo-test` a déjà donné son code du jour. Deux organisations : `acme-cloud`, où
/// `api` a un pipeline, `web` deux et `docs` aucun, et `octo-labs`, où il n'y a que `tools`.
pub fn ready_server() -> FakeServer {
    let server = FakeServer::start();
    server.answer(SESSION, Answer::json(session("octo-test", "verified")));
    server.answer(ORGS, Answer::json(orgs(&["acme-cloud", "octo-labs"])));
    server.answer(CLAIM, with_cookie(Answer::done(), "new-session"));
    server.answer(VERIFY, with_cookie(Answer::done(), "verified-session"));
    server.answer(SIGN_OUT, Answer::done());
    let ci = |id| {
        after_run(
            workflow(id, "CI", "ci.yml"),
            "completed",
            Some("success"),
            120,
        )
    };
    let deploy = workflow(22, "Deploy", "deploy.yml");
    list_repos(
        &server,
        "acme-cloud",
        &[repo(1, "api"), repo(2, "docs"), repo(3, "web")],
    );
    list_workflows(&server, "acme-cloud/api", "main", &[ci(11)]);
    list_workflows(&server, "acme-cloud/docs", "main", &[]);
    list_workflows(&server, "acme-cloud/web", "main", &[ci(21), deploy]);
    let tools = with(
        repo(4, "tools"),
        json!({ "owner": "octo-labs", "fullName": "octo-labs/tools" }),
    );
    list_repos(&server, "octo-labs", &[tools]);
    list_workflows(&server, "octo-labs/tools", "main", &[ci(31)]);
    server
}

/// Le même, mais personne n'est connecté.
pub fn signed_out_server() -> FakeServer {
    let server = ready_server();
    server.answer(SESSION, Answer::refused(401, "unauthorized"));
    server
}
