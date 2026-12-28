//! Ce que les vues lisent du carnet.

use gpui_kit::App;
use jiff::Timestamp;

use super::RepoBook;
use crate::{
    run_plan::{CheckState, Pipeline, RepoKey, RunPlan, Ticked, plan_runs},
    screens::repositories::row::RowView,
    server_api::ApiFailure,
    server_types::{BranchesBody, ReposBody},
};

/// Ce qui est coché, et ce qu'on sait déjà de ce qui partira.
#[derive(Default)]
pub struct Tally {
    pub ticked: usize,
    /// Un pipeline y est choisi.
    pub ready: usize,
    /// Pas encore lus, ou illisibles.
    pub unknown: usize,
    /// Parmi ceux qui lanceront peut-être quelque chose.
    pub on_default_branch: usize,
}

impl RepoBook {
    pub fn list(&self) -> Option<&ReposBody> {
        self.list.as_ref()
    }

    pub fn list_failure(&self) -> Option<&ApiFailure> {
        self.list_failure.as_ref()
    }

    pub fn updated_at(&self) -> Option<Timestamp> {
        self.updated_at
    }

    pub fn is_updating(&self) -> bool {
        self.is_updating
    }

    pub fn is_preparing(&self) -> bool {
        self.is_preparing
    }

    /// Au plus, en une fois.
    pub fn max_runs(&self, cx: &App) -> u64 {
        self.tracker.read(cx).limits().dispatch_max_targets
    }

    pub fn row<'a>(&'a self, repo: &RepoKey, cx: &'a App) -> Option<RowView<'a>> {
        self.row_at(*self.places.get(repo)?, cx)
    }

    pub fn row_at<'a>(&'a self, place: usize, cx: &'a App) -> Option<RowView<'a>> {
        let repo = self.list.as_ref()?.repos.get(place)?;
        let key = RepoKey::of(repo);
        let row = self.rows.get(&key);
        let pipelines = &self.memory.read(cx).preferences().pipelines;
        Some(RowView {
            repo,
            branch: row
                .and_then(|row| row.branch.as_deref())
                .unwrap_or(&repo.default_branch),
            pipelines: row.and_then(|row| row.pipelines.answer()),
            tracker: self.tracker.read(cx),
            remembered: pipelines.get(&key.to_string()).copied(),
            is_ticked: self.selection.contains(&key),
        })
    }

    /// `None` tant qu'on les lit : montrer celles d'avant, puis les remplacer sous le pointeur, ferait
    /// choisir la mauvaise.
    pub fn branches(&self, repo: &RepoKey) -> Option<&Result<BranchesBody, ApiFailure>> {
        let row = self.rows.get(repo)?;
        row.branches
            .answer()
            .filter(|_| row.branches_reading.is_none())
    }

    pub fn state_of(&self, repos: &[RepoKey]) -> CheckState {
        self.selection.state_of(repos)
    }

    /// Ce que lancerait ce qui est coché, tel qu'on le connaît.
    pub fn plan(&self, cx: &App) -> RunPlan {
        let rows = self.selection.repos().iter();
        let rows: Vec<_> = rows.filter_map(|repo| self.row(repo, cx)).collect();
        let ticked: Vec<_> = rows
            .iter()
            .map(|row| Ticked {
                repo: row.key(),
                default_branch: row.repo.default_branch.clone(),
                branch: row.branch.to_owned(),
                page: row.repo.html_url.clone(),
            })
            .collect();
        let row_of = |repo: &RepoKey| self.row(repo, cx);
        plan_runs(
            &ticked,
            |ticked| row_of(&ticked.repo)?.pipelines?.as_deref().ok(),
            |repo| row_of(repo)?.remembered,
            self.max_runs(cx),
        )
    }

    pub fn tally(&self, cx: &App) -> Tally {
        let mut tally = Tally::default();
        for row in self.selection.repos().iter() {
            let Some(row) = self.row(row, cx) else {
                continue;
            };
            tally.ticked += 1;
            match row.pipeline() {
                Some(Pipeline::Chosen(_)) => tally.ready += 1,
                Some(Pipeline::ToChoose | Pipeline::Nothing) => continue,
                None => tally.unknown += 1,
            }
            tally.on_default_branch += usize::from(row.is_on_default_branch());
        }
        tally
    }
}
