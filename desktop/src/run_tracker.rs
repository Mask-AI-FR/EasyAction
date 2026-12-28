//! Les exécutions lancées d'ici, suivies jusqu'à leur fin. Mêmes règles que le site
//! (`domain/runStatus.ts`, `domain/pollingPolicy.ts`), rejouées sur ses exemples ; mais là où il s'arrête, l'app
//! ralentit. Une page se recharge, une fenêtre reste ouverte toute la journée.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{App, AsyncApp, Context, EventEmitter, Task, WeakEntity};
use jiff::{SignedDuration, Timestamp};

use crate::{
    run_plan::RepoKey,
    server_api::{ApiFailure, Gate, ServerApi},
    server_types::{
        DispatchOutcome, DispatchTarget, RunConclusion, RunStatus, RunSummary, RunsBody,
        SessionBodyLimits,
    },
};

/// Le ton d'un état. Un mot l'accompagne toujours : la couleur seule ne dit rien.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Success,
    Failed,
    Running,
    Queued,
    /// Quelqu'un doit regarder.
    Attention,
    Neutral,
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunView {
    pub signal: Signal,
    pub label: &'static str,
}

const fn view(signal: Signal, label: &'static str) -> RunView {
    RunView { signal, label }
}

/// État que plus rien ne confirme, ou valeur plus récente que cette version : à voir sur GitHub.
const UNKNOWN: RunView = view(Signal::Attention, "Status unknown");

pub fn run_view(run: Option<&RunSummary>) -> RunView {
    let Some(run) = run else {
        return view(Signal::Never, "No runs");
    };
    match run.status {
        RunStatus::Queued => view(Signal::Queued, "Queued"),
        RunStatus::Requested => view(Signal::Queued, "Requested"),
        RunStatus::Pending => view(Signal::Queued, "Pending"),
        RunStatus::Waiting => view(Signal::Attention, "Waiting for approval"),
        RunStatus::InProgress => view(Signal::Running, "In progress"),
        RunStatus::Completed => conclusion_view(run.conclusion),
        RunStatus::Unrecognized => UNKNOWN,
    }
}

fn conclusion_view(conclusion: Option<RunConclusion>) -> RunView {
    match conclusion {
        None => view(Signal::Neutral, "Completed"),
        Some(RunConclusion::Success) => view(Signal::Success, "Success"),
        Some(RunConclusion::Failure) => view(Signal::Failed, "Failed"),
        Some(RunConclusion::TimedOut) => view(Signal::Failed, "Timed out"),
        Some(RunConclusion::StartupFailure) => view(Signal::Failed, "Startup failure"),
        Some(RunConclusion::ActionRequired) => view(Signal::Attention, "Action required"),
        Some(RunConclusion::Cancelled) => view(Signal::Neutral, "Cancelled"),
        Some(RunConclusion::Skipped) => view(Signal::Neutral, "Skipped"),
        Some(RunConclusion::Neutral) => view(Signal::Neutral, "Neutral"),
        Some(RunConclusion::Stale) => view(Signal::Neutral, "Stale"),
        Some(RunConclusion::Unrecognized) => UNKNOWN,
    }
}

pub fn is_finished(run: &RunSummary) -> bool {
    run.status == RunStatus::Completed
}

/// Échecs de suite après lesquels le site renonce.
const MAX_FAILURES: u32 = 3;
/// Dépôts relevés au rythme du minimum ; au-delà, l'attente s'allonge par tranche.
const REPOS_PER_STEP: usize = 3;
/// L'attente ne dépasse jamais dix fois le minimum.
const MAX_FACTOR: u64 = 10;
/// Ce minimum, quand le site ne suivrait plus.
const UNHURRIED_SECONDS: u64 = 60;

/// Chaque relevé coûte une requête GitHub par dépôt, sur un quota partagé avec le reste.
pub fn next_check_seconds(min_seconds: u64, repos: usize, failures: u32) -> u64 {
    let steps = repos.div_ceil(REPOS_PER_STEP).max(1) as u64;
    let factor = steps.saturating_mul(2_u64.saturating_pow(failures));
    min_seconds.saturating_mul(factor.min(MAX_FACTOR))
}

pub struct TrackingState {
    /// Depuis le dernier lancement.
    pub elapsed: Duration,
    pub max_minutes: u64,
    pub unfinished: usize,
    pub failures: u32,
}

pub fn keeps_tracking(state: &TrackingState) -> bool {
    state.unfinished > 0
        && state.failures < MAX_FAILURES
        && state.elapsed < Duration::from_secs(state.max_minutes * 60)
}

/// Une exécution lancée d'ici.
pub struct TrackedRun {
    pub target: DispatchTarget,
    pub run_id: u64,
    pub html_url: Option<String>,
    /// L'heure à partir de laquelle GitHub la cherche.
    since: String,
    /// Son dernier état connu ; `None` tant que GitHub ne l'a pas listée.
    latest: Option<RunSummary>,
    /// Plus rien ne le confirme.
    is_lost: bool,
}

impl TrackedRun {
    /// `None` : rien n'a démarré, ou GitHub n'a pas dit sous quel numéro.
    fn of(outcome: &DispatchOutcome, since: &str) -> Option<Self> {
        let DispatchOutcome::Dispatched(started) = outcome else {
            return None;
        };
        Some(Self {
            target: started.target.clone(),
            run_id: started.run_id?,
            html_url: started.html_url.clone(),
            since: since.to_owned(),
            latest: None,
            is_lost: false,
        })
    }

    pub fn view(&self) -> RunView {
        match &self.latest {
            Some(run) if is_finished(run) => run_view(Some(run)),
            _ if self.is_lost => UNKNOWN,
            Some(run) => run_view(Some(run)),
            None => view(Signal::Queued, "Dispatched"),
        }
    }

    pub fn latest(&self) -> Option<&RunSummary> {
        self.latest.as_ref()
    }

    /// Sa page sur GitHub.
    pub fn page(&self) -> Option<&str> {
        let latest = self.latest().map(|run| run.html_url.as_str());
        latest.or(self.html_url.as_deref())
    }

    pub fn is_unfinished(&self) -> bool {
        !self.latest.as_ref().is_some_and(is_finished)
    }
}

/// Ce qu'un relevé demande d'un dépôt.
struct RepoCheck {
    repo: RepoKey,
    ids: Vec<u64>,
    /// Le départ de la plus ancienne. Le plus tard possible : GitHub n'en rend que cent, les plus récentes
    /// d'abord.
    since: String,
}

/// Plafond du serveur (`RunsQuery`).
const MAX_IDS: usize = 100;

pub struct RunTracker {
    api: Arc<ServerApi>,
    limits: SessionBodyLimits,
    /// Dans l'ordre où elles sont parties.
    runs: Vec<TrackedRun>,
    /// Le dernier lancement.
    started_at: Instant,
    failures: u32,
    /// Le relevé en cours, ou l'attente du prochain. La détruire l'abandonne.
    checking: Option<Task<()>>,
    /// La session est à refaire : chaque relevé serait refusé.
    is_paused: bool,
}

impl EventEmitter<Gate> for RunTracker {}

impl RunTracker {
    pub fn new(api: Arc<ServerApi>, limits: SessionBodyLimits, cx: &mut Context<Self>) -> Self {
        Self {
            api,
            limits,
            runs: Vec::new(),
            started_at: cx.background_executor().now(),
            failures: 0,
            checking: None,
            is_paused: false,
        }
    }

    pub fn limits(&self) -> &SessionBodyLimits {
        &self.limits
    }

    pub fn run(&self, run_id: u64) -> Option<&TrackedRun> {
        self.runs.iter().find(|run| run.run_id == run_id)
    }

    /// La plus récente exécution lancée d'ici pour ce pipeline sur cette branche.
    pub fn latest_for(&self, target: &DispatchTarget) -> Option<&TrackedRun> {
        let same = self.runs.iter().filter(|run| run.target == *target);
        same.max_by_key(|run| run.run_id)
    }

    /// Commence le suivi de ce qu'un lancement a démarré, ou prolonge celui qui court déjà.
    pub fn follow(&mut self, outcomes: &[DispatchOutcome], cx: &mut Context<Self>) {
        let since = search_start(cx);
        let fresh = |outcome| TrackedRun::of(outcome, &since);
        let fresh: Vec<_> = outcomes.iter().filter_map(fresh).collect();
        if fresh.is_empty() {
            return;
        }
        self.runs.extend(fresh);
        self.started_at = cx.background_executor().now();
        self.failures = 0;
        self.wait(cx);
        cx.notify();
    }

    /// Ce qu'une lecture en dit, d'où qu'elle vienne : la liste et la barre du bas ne se contredisent pas.
    pub fn learn(&mut self, found: Vec<RunSummary>, cx: &mut Context<Self>) {
        for run in found {
            if let Some(known) = self.runs.iter_mut().find(|known| known.run_id == run.id) {
                known.latest = Some(run);
                known.is_lost = false;
            }
        }
        // Relancée sur GitHub, une exécution finie court de nouveau, sous le même numéro.
        if self.checking.is_none() {
            self.wait(cx);
        }
        cx.notify();
    }

    /// La personne veut du neuf : le prochain relevé n'attend pas son tour.
    pub fn look_again(&mut self, cx: &mut Context<Self>) {
        if !self.is_paused {
            self.failures = 0;
            self.check(cx);
        }
    }

    pub fn pause(&mut self) {
        self.is_paused = true;
        self.checking = None;
    }

    pub fn resume(&mut self, limits: SessionBodyLimits, cx: &mut Context<Self>) {
        self.is_paused = false;
        self.limits = limits;
        self.look_again(cx);
    }

    fn unfinished(&self) -> impl Iterator<Item = &TrackedRun> {
        self.runs.iter().filter(|run| run.is_unfinished())
    }

    fn next_checks(&self) -> Vec<RepoCheck> {
        let mut checks = Vec::<RepoCheck>::new();
        for run in self.unfinished() {
            let repo = RepoKey::from(&run.target);
            match checks.iter_mut().find(|check| check.repo == repo) {
                Some(check) => check.ids.push(run.run_id),
                None => checks.push(RepoCheck {
                    repo,
                    ids: vec![run.run_id],
                    since: run.since.clone(),
                }),
            }
        }
        checks
    }

    /// Le site ne suivrait plus : le dernier lancement est trop vieux, ou trop de relevés ont manqué.
    fn is_overdue(&self, failures: u32, cx: &App) -> bool {
        !keeps_tracking(&TrackingState {
            elapsed: cx.background_executor().now() - self.started_at,
            max_minutes: self.limits.run_track_max_minutes,
            unfinished: self.unfinished().count(),
            failures,
        })
    }

    /// Attend le prochain relevé, s'il reste quelque chose à relever.
    fn wait(&mut self, cx: &mut Context<Self>) {
        let repos = self.next_checks().len();
        if self.is_paused || repos == 0 {
            self.checking = None;
            return;
        }
        let min = self.limits.run_poll_min_seconds;
        let seconds = if self.is_overdue(self.failures, cx) {
            let failures = self.failures.saturating_sub(MAX_FAILURES);
            next_check_seconds(min.max(UNHURRIED_SECONDS), repos, failures)
        } else {
            next_check_seconds(min, repos, self.failures)
        };
        let pause = cx.background_executor().timer(Duration::from_secs(seconds));
        self.checking = Some(cx.spawn(async move |this, cx| {
            pause.await;
            let _ = this.update(cx, Self::check);
        }));
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        self.checking = Some(cx.spawn(async move |this, cx| {
            // `None` : la fenêtre s'est fermée, ou la session est à refaire.
            let _ = check_each_repo(&this, cx).await;
        }));
    }

    fn read_runs(&self, check: RepoCheck, cx: &App) -> Task<Result<RunsBody, ApiFailure>> {
        self.api.ask(cx, move |api| {
            let RepoCheck { repo, ids, since } = check;
            let ids = &ids[..ids.len().min(MAX_IDS)];
            api.runs(&repo.owner, &repo.name, ids, &since)
        })
    }

    /// ÉCHEC OUVERT, en lecture seule : un relevé manqué garde l'état connu tant que le site le garderait.
    /// Ensuite, ce que la réponse ne confirme pas devient « état inconnu », jamais un succès supposé.
    ///
    /// Dit s'il a manqué. `None` : la session est à refaire, et le suivant serait refusé de la même façon.
    fn receive(
        &mut self,
        repo: &RepoKey,
        answer: Result<RunsBody, ApiFailure>,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        if let Some(gate) = answer.as_ref().err().and_then(ApiFailure::gate) {
            self.pause();
            cx.emit(gate);
            return None;
        }
        let is_missed = answer.is_err();
        if self.is_overdue(self.failures + u32::from(is_missed), cx) {
            let runs = self.runs.iter_mut().filter(|run| run.is_unfinished());
            for run in runs.filter(|run| RepoKey::from(&run.target) == *repo) {
                run.is_lost = true;
            }
        }
        let found = answer.map(|body| body.runs);
        self.learn(found.unwrap_or_default(), cx);
        Some(is_missed)
    }

    fn end_check(&mut self, is_missed: bool, cx: &mut Context<Self>) {
        self.failures = if is_missed { self.failures + 1 } else { 0 };
        self.wait(cx);
    }
}

/// Un dépôt après l'autre : chaque réponse se voit dès qu'elle arrive, et le suivi n'occupe jamais le
/// serveur de plus d'une lecture à la fois.
async fn check_each_repo(this: &WeakEntity<RunTracker>, cx: &mut AsyncApp) -> Option<()> {
    let checks = this.read_with(cx, |this, _| this.next_checks()).ok()?;
    let mut is_missed = false;
    for check in checks {
        let repo = check.repo.clone();
        let reading = this
            .read_with(cx, |this, cx| this.read_runs(check, cx))
            .ok()?;
        let answer = reading.await;
        let received = this.update(cx, |this, cx| this.receive(&repo, answer, cx));
        is_missed |= received.ok()??;
    }
    this.update(cx, |this, cx| this.end_check(is_missed, cx))
        .ok()
}

/// L'heure de l'ordinateur, par l'horloge de gpui : c'est elle que les tests font avancer.
pub fn now(cx: &App) -> Timestamp {
    let executor = cx.background_executor().scheduler_executor();
    let time = executor.scheduler().clock().utc_now();
    time.try_into().expect("a clock before the year 10000")
}

/// Dix minutes avant maintenant : l'horloge de cet ordinateur n'est pas celle de GitHub.
fn search_start(cx: &App) -> String {
    let start = now(cx) - SignedDuration::from_mins(10);
    start.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}
