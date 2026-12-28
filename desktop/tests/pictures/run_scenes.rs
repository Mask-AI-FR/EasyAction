//! Lancer : la question, puis ce que ça donne.

use gpui_kit::test::TestWindowExt;
use serde_json::json;

use super::{
    Scene, Studio,
    support::{
        answers::{SESSION, list_workflows, session, workflow},
        busy_org::fill_org,
        fake_server::Answer,
        launches::{DISPATCH, POLL, dispatched, outcome, outcomes, runs, runs_of},
    },
};

impl Studio {
    /// Coche ces dépôts, tous sur `main`, et demande à les lancer.
    fn ask_to_run(&mut self, repos: &[u64]) {
        for repo in repos {
            self.click(("tick", *repo));
        }
        self.click("run");
    }

    /// Coche `api` sur une autre branche que la sienne : aucun nom à écrire.
    fn tick_api_on_release(&mut self) {
        let ci = workflow(20, "CI", "ci.yml");
        list_workflows(&self.server, "acme-cloud/api", "release", &[ci]);
        self.click(("branch", 2_u64));
        self.type_text("release");
        self.press("enter");
        self.click(("tick", 2_u64));
    }

    fn confirm(&mut self) {
        self.type_text("acme-cloud");
        self.click("start");
    }

    /// Coche et lance `storefront` et `api`, qui démarrent ; la fenêtre reste ouverte.
    fn start_two(&mut self) {
        let both = [
            dispatched("storefront", 10, "main", 90_001),
            dispatched("api", 20, "main", 90_002),
        ];
        self.server.answer(DISPATCH, outcomes(&both));
        let running = runs(&[(90_001, "in_progress", None)]);
        self.server.answer(&runs_of("storefront"), running);
        let waiting = runs(&[(90_002, "queued", None)]);
        self.server.answer(&runs_of("api"), waiting);
        self.ask_to_run(&[1, 2]);
        self.confirm();
        self.let_time_pass(POLL);
    }
}

pub const RUN_SCENES: [Scene; 16] = [
    ("question-name-asked", |studio| {
        studio.open_busy_org();
        studio.ask_to_run(&[1, 2, 8]);
    }),
    ("question-name-written", |studio| {
        studio.open_busy_org();
        studio.ask_to_run(&[1, 2, 8]);
        studio.type_text("acme-cloud");
    }),
    ("question-other-branch", |studio| {
        studio.open_busy_org();
        studio.tick_api_on_release();
        studio.click("run");
    }),
    // Le temps de la voir, son bouton attend.
    ("question-just-opened", |studio| {
        studio.open_busy_org();
        studio.tick_api_on_release();
        studio.act_only(|window, cx| window.click("run", cx));
    }),
    // Le dernier lancement est resté sans réponse, et on redemande les mêmes.
    ("question-after-a-doubt", |studio| {
        studio.server.answer(DISPATCH, Answer::cut());
        studio.open_busy_org();
        studio.ask_to_run(&[1, 2]);
        studio.confirm();
        studio.press("escape");
        studio.ask_to_run(&[1, 2, 8]);
    }),
    ("question-with-remarks", |studio| {
        fill_org(&studio.server);
        let route = "GET /api/repos/acme-cloud/infrastructure/workflows?branch=main";
        studio
            .server
            .answer(route, Answer::refused(502, "upstream"));
        studio.open();
        studio.ask_to_run(&[1, 4, 6, 9]);
    }),
    ("question-nothing-to-run", |studio| {
        studio.open_busy_org();
        studio.ask_to_run(&[9]);
    }),
    ("question-many", |studio| {
        studio.open_busy_org();
        studio.click("tick-all");
        studio.click("run");
    }),
    ("run-starting", |studio| {
        studio.open_busy_org();
        studio.ask_to_run(&[1, 2, 8]);
        studio.type_text("acme-cloud");
        studio.act_only(|window, cx| window.click("start", cx));
    }),
    ("run-started", |studio| {
        studio.open_busy_org();
        studio.start_two();
    }),
    ("run-started-behind", |studio| {
        studio.open_busy_org();
        studio.start_two();
        studio.press("escape");
    }),
    ("run-mixed", |studio| {
        let (success, failure) = (Some("success"), Some("failure"));
        for (repo, state) in [
            ("storefront", (90_001, "in_progress", None)),
            ("api", (90_002, "completed", failure)),
            ("customer-portal", (90_003, "completed", success)),
        ] {
            studio.server.answer(&runs_of(repo), runs(&[state]));
        }
        let refused = json!({ "status": "rejected", "code": "no_dispatch_trigger" });
        let untracked = json!({ "status": "dispatched", "runId": null, "htmlUrl": null });
        let unknown = json!({ "status": "unknown", "code": "timeout" });
        let limited = json!({ "status": "not_attempted", "code": "rate_limited" });
        let answer = outcomes(&[
            dispatched("storefront", 10, "main", 90_001),
            dispatched("api", 20, "main", 90_002),
            dispatched("customer-portal", 30, "main", 90_003),
            outcome("infrastructure", 40, "main", refused),
            outcome("design-tokens", 50, "main", untracked),
            outcome("search-indexer", 70, "main", unknown),
            outcome(
                "notifications-delivery-and-retry-worker",
                80,
                "main",
                limited,
            ),
        ]);
        studio.server.answer(DISPATCH, answer);
        studio.open_busy_org();
        studio.ask_to_run(&[1, 2, 3, 4, 5, 7, 8]);
        studio.confirm();
        studio.let_time_pass(POLL);
    }),
    ("run-refused", |studio| {
        let limited = json!({ "code": "rate_limited", "message": "", "retryAfterSeconds": 90 });
        let answer = Answer::refused_with(429, limited);
        studio.server.answer(DISPATCH, answer);
        studio.open_busy_org();
        studio.ask_to_run(&[1, 2]);
        studio.confirm();
    }),
    ("run-unconfirmed", |studio| {
        studio.server.answer(DISPATCH, Answer::cut());
        studio.open_busy_org();
        studio.ask_to_run(&[1, 2]);
        studio.confirm();
    }),
    ("run-many", |studio| {
        let answer = Answer::refused(502, "upstream");
        studio.server.answer(DISPATCH, answer);
        studio.open_busy_org();
        studio.click("tick-all");
        studio.click("run");
        studio.confirm();
    }),
    // La barre du bas la plus chargée : ce qui tourne, et une connexion qui ne se garde pas.
    ("sign-in-not-saved", |studio| {
        fill_org(&studio.server);
        studio.ask_daily_code();
        let verified = Answer::json(session("octo-test", "verified"));
        studio.server.answer(SESSION, verified);
        studio.computer.vault.break_down();
        studio.type_text("123456");
        studio.start_two();
        studio.press("escape");
    }),
];
