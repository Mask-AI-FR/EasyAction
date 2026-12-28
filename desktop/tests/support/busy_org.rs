//! Une organisation comme une vraie, pour regarder les écrans : des états variés, des noms longs, un dépôt
//! illisible. Les dépôts sont numérotés dans l'ordre de la liste, du plus récent au plus ancien.

use serde_json::{Value, json};

use super::{
    answers::{after_run, ago, api_branches, list_repos, list_workflows, repo, with, workflow},
    fake_server::{Answer, FakeServer},
};

/// Le nom, la visibilité et le langage de chaque dépôt.
const REPOS: [(&str, &str, &str); 24] = [
    ("storefront", "private", "TypeScript"),
    ("api", "private", "Rust"),
    ("customer-portal", "private", "TypeScript"),
    ("infrastructure", "private", "HCL"),
    ("design-tokens", "public", "CSS"),
    ("mobile-app", "private", "Kotlin"),
    ("search-indexer", "private", "Go"),
    (
        "notifications-delivery-and-retry-worker",
        "private",
        "Python",
    ),
    ("documentation", "public", "MDX"),
    ("auth-gateway", "private", "Go"),
    ("image-resizer", "private", "Rust"),
    ("analytics-export", "private", "Python"),
    ("status-page", "public", "TypeScript"),
    ("release-tools", "internal", "Shell"),
    ("billing-worker", "private", "Python"),
    ("legacy-admin", "private", "PHP"),
    ("feature-flags", "internal", "Go"),
    ("email-templates", "private", "HTML"),
    ("load-tests", "private", "JavaScript"),
    ("data-pipeline", "private", "Python"),
    ("partner-sdk", "public", "TypeScript"),
    ("sandbox", "private", "Rust"),
    ("brand-assets", "public", "SVG"),
    ("intranet", "internal", "Ruby"),
];

const MINUTES_PER_DAY: i64 = 24 * 60;

/// Les pipelines d'un dépôt, vus de `main`. `None` : le serveur ne sait pas les lire.
fn workflows_of(id: u64) -> Option<Vec<Value>> {
    let run = |name: &str, file: &str, status: &str, conclusion: Option<&str>, minutes: i64| {
        let one = workflow(id * 10, name, file);
        Some(vec![after_run(one, status, conclusion, minutes)])
    };
    let done = |name: &str, file: &str, conclusion: &str, minutes: i64| {
        run(name, file, "completed", Some(conclusion), minutes)
    };
    match id {
        1 => run("Build and deploy", "deploy.yml", "in_progress", None, 2),
        2 => done("CI", "ci.yml", "failure", 14),
        3 => done("Test and publish", "publish.yml", "success", 40),
        4 => run("Terraform apply", "apply.yml", "waiting", None, 62),
        5 => done("Release", "release.yml", "success", 190),
        6 | 20 => Some(vec![
            workflow(id * 10, "Android", "android.yml"),
            workflow(id * 10 + 1, "iOS", "ios.yml"),
            workflow(id * 10 + 2, "Store screenshots", "screenshots.yml"),
        ]),
        7 => run("CI", "ci.yml", "queued", None, 0),
        8 => done(
            "Build, test and push the image",
            "image.yml",
            "success",
            MINUTES_PER_DAY,
        ),
        9 | 23 => Some(Vec::new()),
        11 => done("CI", "ci.yml", "cancelled", 3 * MINUTES_PER_DAY),
        12 => done("Nightly export", "nightly.yml", "timed_out", 540),
        14 => Some(vec![workflow(id * 10, "Release", "release.yml")]),
        15 => None,
        _ => done("CI", "ci.yml", "success", id as i64 * MINUTES_PER_DAY),
    }
}

/// Remplit `acme-cloud`.
pub fn fill_org(server: &FakeServer) {
    let repos = REPOS
        .iter()
        .zip(1_u64..)
        .map(|((name, visibility, language), id)| {
            let details = json!({
                "visibility": visibility,
                "language": language,
                "pushedAt": ago(id as i64 * 90),
            });
            with(repo(id, name), details)
        });
    list_repos(server, "acme-cloud", &repos.collect::<Vec<_>>());
    for ((name, ..), id) in REPOS.iter().zip(1..) {
        let name = format!("acme-cloud/{name}");
        match workflows_of(id) {
            Some(workflows) => list_workflows(server, &name, "main", &workflows),
            None => server.answer(
                &format!("GET /api/repos/{name}/workflows?branch=main"),
                Answer::refused(502, "upstream"),
            ),
        }
    }
    api_branches(server);
}
