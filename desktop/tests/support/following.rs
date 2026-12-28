//! Le suivi des exécutions, seul devant un vrai serveur local, avec une heure que le test avance.

use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

use easyactions_desktop::{
    run_tracker::{RunTracker, now},
    server_api::{Gate, ServerApi},
    server_types::{DispatchOutcome, SessionBodyLimits},
};
use gpui_kit::{AppContext, Entity, TestAppContext};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::{
    fake_server::{Answer, FakeServer},
    launches::{run_states, runs},
};

const LIMITS: SessionBodyLimits = SessionBodyLimits {
    dispatch_max_targets: 50,
    run_poll_min_seconds: 5,
    run_track_max_minutes: 60,
};

pub struct Following<'a> {
    pub cx: &'a mut TestAppContext,
    pub server: FakeServer,
    pub tracker: Entity<RunTracker>,
    pub gates: Rc<RefCell<Vec<Gate>>>,
    /// Les exécutions lancées, dans l'ordre.
    started: Vec<u64>,
}

impl<'a> Following<'a> {
    pub fn new(cx: &'a mut TestAppContext) -> Self {
        let server = FakeServer::start();
        let api = Arc::new(ServerApi::new(server.address()));
        let tracker = cx.new(|cx| RunTracker::new(api, LIMITS, cx));
        let gates = Rc::<RefCell<Vec<_>>>::default();
        cx.update(|cx| {
            let met = gates.clone();
            cx.subscribe(&tracker, move |_, gate, _| met.borrow_mut().push(*gate))
                .detach();
        });
        Self {
            cx,
            server,
            tracker,
            gates,
            started: Vec::new(),
        }
    }

    pub fn start(&mut self, outcomes: Value) {
        let outcomes: Vec<DispatchOutcome> = serde_json::from_value(outcomes).expect("outcomes");
        self.started
            .extend(outcomes.iter().filter_map(|outcome| match outcome {
                DispatchOutcome::Dispatched(started) => started.run_id,
                _ => None,
            }));
        self.tracker
            .update(self.cx, |tracker, cx| tracker.follow(&outcomes, cx));
    }

    /// Ce que GitHub dit maintenant des exécutions de ce dépôt.
    pub fn lists(&self, repo: &str, states: &[(u64, &str, Option<&str>)]) {
        self.server.answer(&path_of(repo), runs(states));
    }

    /// GitHub ne répond plus pour ce dépôt.
    pub fn misses(&self, repo: &str) {
        let answer = Answer::refused(502, "upstream");
        self.server.answer(&path_of(repo), answer);
    }

    /// La liste des dépôts vient de lire ces exécutions.
    pub fn learns(&mut self, states: &[(u64, &str, Option<&str>)]) {
        let found: Vec<_> = serde_json::from_value(run_states(states)).expect("runs");
        self.tracker
            .update(self.cx, |tracker, cx| tracker.learn(found, cx));
    }

    pub fn wait(&mut self, seconds: u64) {
        self.cx
            .executor()
            .advance_clock(Duration::from_secs(seconds));
        self.cx.run_until_parked();
    }

    /// Le temps passe au rythme des relevés.
    pub fn live(&mut self, minutes: u64) {
        for _ in 0..minutes * 60 / LIMITS.run_poll_min_seconds {
            self.wait(LIMITS.run_poll_min_seconds);
        }
    }

    /// Les relevés arrivés depuis la dernière fois, dépôt par dépôt.
    pub fn checks(&self) -> Vec<String> {
        let calls = self.server.calls();
        self.server.forget_calls();
        calls.into_iter().map(|call| call.route).collect()
    }

    /// Le prochain relevé part au bout de ce temps, et pas avant.
    #[track_caller]
    pub fn assert_next_check(&mut self, seconds: u64) {
        self.checks();
        self.wait(seconds - 1);
        assert_eq!(self.checks(), Vec::<String>::new(), "before {seconds} s");
        self.wait(1);
        assert_ne!(self.checks(), Vec::<String>::new(), "after {seconds} s");
    }

    pub fn labels(&self) -> Vec<&'static str> {
        self.tracker.read_with(self.cx, |tracker, _| {
            let runs = self.started.iter().map(|id| tracker.run(*id));
            runs.map(|run| run.expect("a followed run").view().label)
                .collect()
        })
    }

    pub fn now(&self) -> Timestamp {
        self.cx.read(now)
    }

    pub fn look_again(&mut self) {
        self.tracker.update(self.cx, RunTracker::look_again);
        self.cx.run_until_parked();
    }

    pub fn resume(&mut self) {
        self.tracker
            .update(self.cx, |tracker, cx| tracker.resume(LIMITS, cx));
        self.cx.run_until_parked();
    }
}

pub fn started(repo: &str, run_id: u64) -> Value {
    json!({
        "status": "dispatched",
        "target": { "owner": "octo-org", "repo": repo, "workflowId": 7, "ref": "main" },
        "runId": run_id,
        "htmlUrl": format!("https://github.example/octo-org/{repo}/actions/runs/{run_id}"),
    })
}

pub fn path_of(repo: &str) -> String {
    format!("GET /api/repos/octo-org/{repo}/runs")
}
