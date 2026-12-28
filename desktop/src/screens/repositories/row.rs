//! Une ligne de la liste : ce que le serveur en a dit, et la branche qu'on y a choisie.

use std::time::Duration;

use gpui_kit::Task;
use jiff::Timestamp;

use crate::{
    run_plan::{Pipeline, RepoKey, active_pipelines, pipeline_of},
    run_tracker::{RunTracker, RunView, TrackedRun, is_finished, run_view},
    server_api::ApiFailure,
    server_types::{
        ApiErrorCode, BranchesBody, DispatchTarget, RepoSummary, RunSummary, WorkflowSummary,
    },
};

/// Comme le site (`CACHE_TTL_MS`, `app/services/api-client.ts`).
const FRESH_FOR: Duration = Duration::from_secs(60);
/// Une exécution qui dure se relit au bout du vingtième de ce qu'elle a déjà duré, et de dix minutes au plus :
/// certaines attendent des jours qu'on les approuve, et chaque lecture coûte deux requêtes GitHub.
const AGE_PER_WAIT: u32 = 20;
const LONGEST_WAIT: Duration = Duration::from_secs(10 * 60);

/// Qui attend une nouvelle réponse.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Due {
    Nobody,
    /// L'heure a passé, sans que personne ne demande rien.
    Clock,
    Person,
}

/// La dernière réponse du serveur à une question, et s'il faut la reposer.
pub struct Kept<T> {
    answer: Option<Result<T, ApiFailure>>,
    answered_at: Option<Timestamp>,
    asked_at: Option<Timestamp>,
    due: Due,
    /// La question en route est celle de l'horloge.
    is_quiet: bool,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self {
            answer: None,
            answered_at: None,
            asked_at: None,
            due: Due::Person,
            is_quiet: false,
        }
    }
}

impl<T> Kept<T> {
    /// `None` : on l'attend.
    pub fn answer(&self) -> Option<&Result<T, ApiFailure>> {
        self.answer.as_ref()
    }

    pub fn is_due(&self) -> bool {
        self.due != Due::Nobody
    }

    pub fn renew(&mut self) {
        self.due = Due::Person;
    }

    pub fn renew_if_old(&mut self, now: Timestamp) {
        if is_past(self.answered_at, FRESH_FOR, now) {
            self.renew();
        }
    }

    /// Quand on va s'en servir : un échec ne suffit pas.
    pub fn renew_if_unsure(&mut self, now: Timestamp) {
        self.renew_if_old(now);
        if matches!(self.answer, Some(Err(_))) {
            self.renew();
        }
    }

    /// D'office, au bout de ce temps. Il court depuis la question, et non depuis la réponse : une lecture
    /// manquée attend elle aussi son tour.
    pub fn renew_quietly(&mut self, wait: Duration, now: Timestamp) {
        if !self.is_due() && is_past(self.asked_at, wait, now) {
            self.due = Due::Clock;
        }
    }

    /// La question part. Redemandée entre-temps, elle repartira après la réponse.
    pub fn ask(&mut self, now: Timestamp) {
        self.is_quiet = self.due == Due::Clock;
        self.due = Due::Nobody;
        self.asked_at = Some(now);
        if matches!(self.answer, Some(Err(_))) {
            self.answer = None;
        }
    }

    /// ÉCHEC OUVERT quand personne n'a rien demandé : ce qu'on savait reste, et la question reviendra.
    pub fn receive(&mut self, answer: Result<T, ApiFailure>, now: Timestamp) {
        if self.is_quiet && answer.is_err() {
            return;
        }
        self.answer = Some(answer);
        self.answered_at = Some(now);
    }
}

/// À l'heure de l'ordinateur, qui continue quand il dort : au réveil, ce qui a été lu la veille est vieux.
/// Reculée entre-temps, elle ne dit plus l'âge de rien : c'est à relire.
fn is_past(then: Option<Timestamp>, wait: Duration, now: Timestamp) -> bool {
    then.is_some_and(|then| {
        let passed = Duration::try_from(now.duration_since(then));
        !passed.is_ok_and(|passed| passed < wait)
    })
}

/// Pourquoi un dépôt n'a pas pu être lu : pour un « introuvable », `ApiFailure::heading` parle de
/// l'organisation.
pub fn failure_reason(failure: &ApiFailure) -> &'static str {
    match failure {
        ApiFailure::Refused(refusal) if refusal.code == ApiErrorCode::NotFound => {
            "Not found on GitHub"
        }
        _ => failure.heading(),
    }
}

#[derive(Default)]
pub struct Row {
    /// `None` : celle par défaut, même si elle change de nom.
    pub branch: Option<String>,
    pub pipelines: Kept<Vec<WorkflowSummary>>,
    pub branches: Kept<BranchesBody>,
    /// La détruire l'abandonne.
    pub branches_reading: Option<Task<()>>,
}

/// La même, telle qu'elle se montre.
pub struct RowView<'a> {
    pub repo: &'a RepoSummary,
    pub branch: &'a str,
    pub pipelines: Option<&'a Result<Vec<WorkflowSummary>, ApiFailure>>,
    /// Ce qui a été lancé d'ici.
    pub tracker: &'a RunTracker,
    /// Le pipeline que la personne a retenu pour ce dépôt.
    pub remembered: Option<u64>,
    pub is_ticked: bool,
}

/// La dernière exécution d'un pipeline, d'où qu'on la connaisse.
pub struct LastRun<'a> {
    pub state: RunView,
    /// `None` : il n'a jamais tourné, ou GitHub ne l'a pas encore listée.
    pub run: Option<&'a RunSummary>,
    pub page: Option<&'a str>,
}

impl LastRun<'_> {
    pub fn started_at(&self) -> Option<Timestamp> {
        started_at(self.run?)
    }
}

fn started_at(run: &RunSummary) -> Option<Timestamp> {
    let date = run.started_at.as_deref().unwrap_or(&run.created_at);
    date.parse().ok()
}

impl<'a> RowView<'a> {
    pub fn key(&self) -> RepoKey {
        RepoKey::of(self.repo)
    }

    pub fn is_on_default_branch(&self) -> bool {
        self.branch == self.repo.default_branch
    }

    /// `None` : pas encore lu, ou illisible.
    pub fn pipeline(&self) -> Option<Pipeline<'a>> {
        let workflows = self.pipelines?.as_ref().ok()?;
        Some(pipeline_of(workflows, self.remembered))
    }

    /// Y a-t-il plusieurs pipelines entre lesquels choisir ?
    pub fn has_choice(&self) -> bool {
        let workflows = self.pipelines.and_then(|answer| answer.as_ref().ok());
        workflows.is_some_and(|workflows| active_pipelines(workflows).nth(1).is_some())
    }

    fn chosen(&self) -> Option<&'a WorkflowSummary> {
        match self.pipeline()? {
            Pipeline::Chosen(workflow) => Some(workflow),
            Pipeline::ToChoose | Pipeline::Nothing => None,
        }
    }

    /// La dernière exécution du pipeline choisi. `None` : aucun n'est choisi.
    pub fn last_run(&self) -> Option<LastRun<'a>> {
        let workflow = self.chosen()?;
        let listed = workflow.latest_run.as_ref();
        Some(match self.started(workflow) {
            Some(started) => LastRun {
                state: started.view(),
                run: started.latest(),
                page: started.page(),
            },
            None => LastRun {
                state: run_view(listed),
                run: listed,
                page: listed.map(|run| run.html_url.as_str()),
            },
        })
    }

    /// Au bout de combien de temps relire la ligne d'office. `None` : jamais, parce que plus rien n'y court,
    /// ou que le suivi de ce qui a été lancé d'ici s'en occupe.
    pub fn rereads_after(&self, now: Timestamp) -> Option<Duration> {
        let workflow = self.chosen()?;
        let run = workflow.latest_run.as_ref();
        let run = run.filter(|run| !is_finished(run) && self.started(workflow).is_none())?;
        let lasted = started_at(run).map(|start| now.duration_since(start));
        // Une date illisible, ou à venir : c'est tout juste.
        let lasted = lasted.and_then(|lasted| lasted.try_into().ok());
        let lasted: Duration = lasted.unwrap_or_default();
        Some((lasted / AGE_PER_WAIT).clamp(FRESH_FOR, LONGEST_WAIT))
    }

    /// Ce qui a été lancé d'ici, si personne n'en a lancé une autre depuis : GitHub numérote dans l'ordre.
    fn started(&self, workflow: &WorkflowSummary) -> Option<&'a TrackedRun> {
        let started = self.tracker.latest_for(&DispatchTarget {
            owner: self.repo.owner.clone(),
            repo: self.repo.name.clone(),
            workflow_id: workflow.id,
            r#ref: self.branch.to_owned(),
        });
        let listed = workflow.latest_run.as_ref().map(|run| run.id);
        started.filter(|started| listed <= Some(started.run_id))
    }
}
