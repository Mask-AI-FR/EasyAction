//! Ce qu'on coche, et ce qui partira. Mêmes règles que le site (`domain/selection.ts`,
//! `domain/dispatchPlan.ts`), rejouées sur ses exemples ; le serveur revérifie tout de son côté.

use std::{collections::HashSet, fmt};

use crate::server_types::{DispatchTarget, RepoSummary, WorkflowState, WorkflowSummary};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RepoKey {
    pub owner: String,
    pub name: String,
}

impl RepoKey {
    pub fn of(repo: &RepoSummary) -> Self {
        Self {
            owner: repo.owner.clone(),
            name: repo.name.clone(),
        }
    }
}

impl From<&DispatchTarget> for RepoKey {
    fn from(target: &DispatchTarget) -> Self {
        Self {
            owner: target.owner.clone(),
            name: target.repo.clone(),
        }
    }
}

/// `organisation/dépôt`, comme sur GitHub et dans le fichier des pipelines retenus.
impl fmt::Display for RepoKey {
    fn fmt(&self, text: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(text, "{}/{}", self.owner, self.name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Nothing,
    Some,
    All,
}

/// Les dépôts cochés, dans l'ordre où ils l'ont été : celui de la confirmation et du départ.
#[derive(Default)]
pub struct Selection {
    repos: Vec<RepoKey>,
}

impl Selection {
    pub fn repos(&self) -> &[RepoKey] {
        &self.repos
    }

    pub fn contains(&self, repo: &RepoKey) -> bool {
        self.repos.contains(repo)
    }

    pub fn toggle(&mut self, repo: &RepoKey) {
        let is_ticked = self.contains(repo);
        self.set_all([repo], !is_ticked);
    }

    /// Ce qui est déjà coché garde sa place.
    pub fn set_all<'a>(&mut self, repos: impl IntoIterator<Item = &'a RepoKey>, is_ticked: bool) {
        if is_ticked {
            let known: HashSet<_> = self.repos.iter().cloned().collect();
            let missing = repos.into_iter().filter(|repo| !known.contains(repo));
            self.repos.extend(missing.cloned());
        } else {
            let removed: HashSet<_> = repos.into_iter().collect();
            self.repos.retain(|repo| !removed.contains(repo));
        }
    }

    pub fn state_of<'a>(&self, repos: impl IntoIterator<Item = &'a RepoKey>) -> CheckState {
        let ticked: HashSet<_> = self.repos.iter().collect();
        let (mut total, mut found) = (0, 0);
        for repo in repos {
            total += 1;
            found += usize::from(ticked.contains(repo));
        }
        match found {
            0 => CheckState::Nothing,
            _ if found == total => CheckState::All,
            _ => CheckState::Some,
        }
    }
}

/// Un dépôt coché, et la branche de sa ligne.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticked {
    pub repo: RepoKey,
    pub default_branch: String,
    pub branch: String,
    /// Sa page sur GitHub.
    pub page: String,
}

/// Le pipeline d'une ligne.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pipeline<'a> {
    Chosen(&'a WorkflowSummary),
    /// Plusieurs sont actifs et la personne n'en a retenu aucun : rien ne part.
    ToChoose,
    /// Aucun n'est actif.
    Nothing,
}

/// Ceux qu'on peut lancer.
pub fn active_pipelines(
    workflows: &[WorkflowSummary],
) -> impl Iterator<Item = &WorkflowSummary> + Clone {
    let is_active = |workflow: &&WorkflowSummary| workflow.state == WorkflowState::Active;
    workflows.iter().filter(is_active)
}

/// Celui que la personne a retenu s'il est encore actif, sinon le seul actif.
pub fn pipeline_of(workflows: &[WorkflowSummary], remembered: Option<u64>) -> Pipeline<'_> {
    let mut active = active_pipelines(workflows);
    let kept = active
        .clone()
        .find(|workflow| Some(workflow.id) == remembered);
    match (kept, active.next(), active.next()) {
        (Some(kept), ..) => Pipeline::Chosen(kept),
        (None, Some(only), None) => Pipeline::Chosen(only),
        (None, Some(_), Some(_)) => Pipeline::ToChoose,
        (None, None, _) => Pipeline::Nothing,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedRun {
    pub target: DispatchTarget,
    pub workflow_name: String,
    pub workflow_path: String,
    /// Souvent un déploiement en production.
    pub is_on_default_branch: bool,
    /// La page du dépôt sur GitHub : ses exécutions s'y voient, même quand on ne sait pas laquelle est la
    /// sienne.
    pub repo_page: String,
}

/// Ce qui partira, et tout ce que la confirmation doit dire. ÉCHEC FERMÉ : un dépôt dont on ne sait pas
/// quoi lancer ne lance rien, et il est nommé.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunPlan {
    pub runs: Vec<PlannedRun>,
    pub empty: Vec<RepoKey>,
    pub unchosen: Vec<RepoKey>,
    /// Leurs pipelines n'ont pas pu être lus.
    pub unreadable: Vec<RepoKey>,
    pub is_over_limit: bool,
}

impl RunPlan {
    pub fn default_branch_count(&self) -> usize {
        let on_default_branch = self.runs.iter().filter(|run| run.is_on_default_branch);
        on_default_branch.count()
    }
}

/// `workflows_of` rend `None` quand les pipelines d'une ligne n'ont pas pu être lus.
pub fn plan_runs<'a>(
    ticked: &[Ticked],
    workflows_of: impl Fn(&Ticked) -> Option<&'a [WorkflowSummary]>,
    remembered_of: impl Fn(&RepoKey) -> Option<u64>,
    max_runs: u64,
) -> RunPlan {
    let mut plan = RunPlan::default();
    for row in ticked {
        let repo = row.repo.clone();
        let Some(workflows) = workflows_of(row) else {
            plan.unreadable.push(repo);
            continue;
        };
        match pipeline_of(workflows, remembered_of(&repo)) {
            Pipeline::Chosen(workflow) => plan.runs.push(planned(row, workflow)),
            Pipeline::ToChoose => plan.unchosen.push(repo),
            Pipeline::Nothing => plan.empty.push(repo),
        }
    }
    plan.is_over_limit = plan.runs.len() as u64 > max_runs;
    plan
}

fn planned(row: &Ticked, workflow: &WorkflowSummary) -> PlannedRun {
    PlannedRun {
        target: DispatchTarget {
            owner: row.repo.owner.clone(),
            repo: row.repo.name.clone(),
            workflow_id: workflow.id,
            r#ref: row.branch.clone(),
        },
        workflow_name: workflow.name.clone(),
        workflow_path: workflow.path.clone(),
        is_on_default_branch: row.branch == row.default_branch,
        repo_page: row.page.clone(),
    }
}
