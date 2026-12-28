//! Un pipeline qu'on a demandé de lancer, et ce qu'il est devenu.

use crate::{
    run_plan::PlannedRun,
    run_tracker::{RunTracker, RunView, Signal, TrackedRun},
    screens::elements::web_page,
    server_types::{DispatchOutcome, DispatchOutcomeNotAttemptedCode, DispatchRejection},
};

pub struct Line {
    pub run: PlannedRun,
    pub fate: Fate,
}

#[derive(Clone, Copy)]
pub enum Fate {
    /// La demande est en route.
    Sending,
    /// Rien n'est parti ; on dit pourquoi.
    NotStarted(RunView),
    /// Personne ne l'a confirmé : c'est peut-être parti.
    Unconfirmed,
    /// Suivi, sous ce numéro.
    Followed(u64),
    /// Parti, mais GitHub n'a pas dit sous quel numéro.
    Unfollowed,
}

/// Les cases du compte, dans l'ordre où on les dit : d'abord ce qui bouge, puis ce qui demande quelqu'un.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Running,
    Failed,
    ToCheck,
    NotStarted,
    Succeeded,
    /// Annulée, ignorée, périmée : finie sans dire si c'était bon.
    Ended,
}

impl Group {
    pub const ALL: [Self; 6] = [
        Self::Running,
        Self::Failed,
        Self::ToCheck,
        Self::NotStarted,
        Self::Succeeded,
        Self::Ended,
    ];

    pub fn signal(self) -> Signal {
        match self {
            Self::Running => Signal::Running,
            Self::Failed | Self::NotStarted => Signal::Failed,
            Self::ToCheck => Signal::Attention,
            Self::Succeeded => Signal::Success,
            Self::Ended => Signal::Neutral,
        }
    }

    /// Après un nombre : « 2 running ».
    pub fn words(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Failed => "failed",
            Self::ToCheck => "to check",
            Self::NotStarted => "not started",
            Self::Succeeded => "succeeded",
            Self::Ended => "ended without a result",
        }
    }
}

impl Fate {
    /// ÉCHEC FERMÉ : une issue qui manque, ou que cette version ne connaît pas, reste un doute.
    pub fn of(outcome: Option<&DispatchOutcome>) -> Self {
        match outcome {
            Some(DispatchOutcome::Dispatched(started)) => {
                started.run_id.map_or(Self::Unfollowed, Self::Followed)
            }
            Some(DispatchOutcome::Rejected(refused)) => Self::NotStarted(RunView {
                signal: Signal::Failed,
                label: rejection_label(refused.code),
            }),
            Some(DispatchOutcome::NotAttempted(kept)) => Self::NotStarted(RunView {
                signal: Signal::Neutral,
                label: match kept.code {
                    DispatchOutcomeNotAttemptedCode::RateLimited => "Not sent: rate limit",
                    DispatchOutcomeNotAttemptedCode::Unauthorized => "Not sent: signed out",
                    DispatchOutcomeNotAttemptedCode::Unrecognized => "Not sent",
                },
            }),
            Some(DispatchOutcome::Unknown(_) | DispatchOutcome::Unrecognized) | None => {
                Self::Unconfirmed
            }
        }
    }
}

/// Mêmes mots que le site (`REJECTION_LABEL`, `dispatch-confirm.ts`).
fn rejection_label(code: DispatchRejection) -> &'static str {
    match code {
        DispatchRejection::NoDispatchTrigger => "No workflow_dispatch trigger",
        DispatchRejection::MissingInputs => "Needs inputs",
        DispatchRejection::RefNotFound => "Branch not found",
        DispatchRejection::NotFound => "Workflow not found",
        DispatchRejection::SsoRequired => "Single sign-on required",
        DispatchRejection::Forbidden
        | DispatchRejection::Unprocessable
        | DispatchRejection::Unrecognized => "Refused by GitHub",
    }
}

impl Line {
    fn tracked<'a>(&self, tracker: &'a RunTracker) -> Option<&'a TrackedRun> {
        match self.fate {
            Fate::Followed(run_id) => tracker.run(run_id),
            _ => None,
        }
    }

    /// Personne ne l'a confirmé : ce pipeline tourne peut-être.
    pub fn is_in_doubt(&self) -> bool {
        matches!(self.fate, Fate::Unconfirmed)
    }

    /// Suivi, et sans fin connue.
    pub fn is_unfinished(&self, tracker: &RunTracker) -> bool {
        self.tracked(tracker).is_some_and(TrackedRun::is_unfinished)
    }

    pub fn state(&self, tracker: &RunTracker) -> RunView {
        let look = |label| RunView {
            signal: Signal::Attention,
            label,
        };
        match self.fate {
            Fate::Sending => RunView {
                signal: Signal::Running,
                label: "Starting…",
            },
            Fate::NotStarted(state) => state,
            Fate::Unconfirmed => look("Unconfirmed: check GitHub"),
            Fate::Followed(_) | Fate::Unfollowed => self
                .tracked(tracker)
                .map_or(look("Dispatched, not tracked"), TrackedRun::view),
        }
    }

    pub fn group(&self, tracker: &RunTracker) -> Group {
        if matches!(self.fate, Fate::NotStarted(_)) {
            return Group::NotStarted;
        }
        match self.state(tracker).signal {
            Signal::Running | Signal::Queued => Group::Running,
            Signal::Failed => Group::Failed,
            Signal::Attention => Group::ToCheck,
            Signal::Success => Group::Succeeded,
            Signal::Neutral | Signal::Never => Group::Ended,
        }
    }

    /// La page de son exécution, ou celle de toutes celles du dépôt.
    pub fn page(&self, tracker: &RunTracker) -> Option<String> {
        let run = self.tracked(tracker).and_then(TrackedRun::page);
        let all = || format!("{}/actions", self.run.repo_page);
        web_page(&run.map_or_else(all, str::to_owned))
    }
}
