//! Ce qu'on sait des dépôts de l'organisation ouverte, et ce qu'on y a coché.
//!
//! Chaque lecture coûte des requêtes GitHub. Une ligne est lue quand elle arrive à l'écran, relue quand elle y
//! revient après une minute, et chaque fois que la personne le demande. D'office, seulement tant qu'il y court
//! une exécution que personne ne suit : la ligne la dirait en cours des heures après sa fin.

mod view;

use std::{collections::HashMap, sync::Arc};

use gpui_kit::{Context, Entity, EventEmitter, Task};
use jiff::Timestamp;

pub use self::view::Tally;
use super::{read_queue::ReadQueue, row::Row};
use crate::{
    run_plan::{RepoKey, Selection},
    run_tracker::{RunTracker, now},
    screens::memory::Memory,
    server_api::{ApiFailure, Gate, ServerApi},
    server_types::{BranchesBody, ReposBody, WorkflowsBody},
};

pub enum BookEvent {
    /// Une autre organisation : plus rien de la précédente.
    Opened,
    /// La liste vient d'être lue.
    Listed,
    /// Tout ce qui est coché vient d'être lu, comme `prepare` l'a demandé.
    Prepared,
    /// Le serveur demande de repasser par l'entrée.
    Interrupted(Gate),
}

pub struct RepoBook {
    api: Arc<ServerApi>,
    memory: Entity<Memory>,
    tracker: Entity<RunTracker>,
    org: Option<String>,
    list: Option<ReposBody>,
    /// La place de chaque dépôt dans la liste.
    places: HashMap<RepoKey, usize>,
    list_failure: Option<ApiFailure>,
    /// La détruire l'abandonne.
    list_reading: Option<Task<()>>,
    updated_at: Option<Timestamp>,
    rows: HashMap<RepoKey, Row>,
    selection: Selection,
    /// De haut en bas.
    on_screen: Vec<RepoKey>,
    queue: ReadQueue<RepoKey, Task<()>>,
    /// La personne a demandé du neuf, et tout n'est pas encore arrivé.
    is_updating: bool,
    /// On lit ce qui est coché, avant de lancer.
    is_preparing: bool,
    /// La session est à refaire : chaque lecture serait refusée.
    is_paused: bool,
}

impl EventEmitter<BookEvent> for RepoBook {}

impl RepoBook {
    pub fn new(api: Arc<ServerApi>, memory: Entity<Memory>, tracker: Entity<RunTracker>) -> Self {
        Self {
            api,
            memory,
            tracker,
            org: None,
            list: None,
            places: HashMap::new(),
            list_failure: None,
            list_reading: None,
            updated_at: None,
            rows: HashMap::new(),
            selection: Selection::default(),
            on_screen: Vec::new(),
            queue: ReadQueue::default(),
            is_updating: false,
            is_preparing: false,
            is_paused: false,
        }
    }

    /// Rouvrir la même ne change rien. GitHub ne distingue pas la casse.
    pub fn open(&mut self, org: Option<&str>, cx: &mut Context<Self>) {
        let is_same = match (&self.org, org) {
            (Some(current), Some(wanted)) => current.eq_ignore_ascii_case(wanted),
            (current, wanted) => current.is_none() && wanted.is_none(),
        };
        if is_same {
            return;
        }
        *self = Self::new(self.api.clone(), self.memory.clone(), self.tracker.clone());
        self.org = org.map(str::to_owned);
        cx.emit(BookEvent::Opened);
        self.refresh(cx);
    }

    /// Relit tout. Sans effet tant que la demande d'avant n'a pas abouti : une touche tenue enfoncée se
    /// répète trente fois par seconde.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(org) = self.org.clone().filter(|_| !self.is_updating) else {
            return;
        };
        self.is_updating = true;
        self.is_preparing = false;
        self.is_paused = false;
        if self.list.is_none() {
            self.list_failure = None;
        }
        self.tracker.update(cx, RunTracker::look_again);
        let asked = self.api.ask(cx, move |api| api.repos(&org));
        self.list_reading = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            // Une erreur ici : la fenêtre s'est fermée entre-temps.
            let _ = this.update(cx, |this, cx| this.receive_list(answer, cx));
        }));
        cx.notify();
    }

    fn receive_list(&mut self, answer: Result<ReposBody, ApiFailure>, cx: &mut Context<Self>) {
        self.list_reading = None;
        match answer {
            Ok(list) => self.adopt(list, cx),
            Err(failure) => {
                if let Some(gate) = failure.gate() {
                    return self.interrupt(gate, cx);
                }
                // ÉCHEC OUVERT : ce qu'on savait reste à l'écran, avec son âge. Relire les lignes une à une
                // n'apprendrait rien de plus, et userait le quota de GitHub quand c'est lui qui refuse : ne
                // partent que celles dont la lecture a été coupée.
                self.list_failure = Some(failure);
                self.read_more(cx);
            }
        }
        cx.notify();
    }

    fn adopt(&mut self, list: ReposBody, cx: &mut Context<Self>) {
        let keys = list.repos.iter().map(RepoKey::of);
        self.places = keys.zip(0..).collect();
        self.rows.retain(|repo, _| self.places.contains_key(repo));
        for row in self.rows.values_mut() {
            row.pipelines.renew();
            row.branches.renew();
        }
        let ticked = self.selection.repos().iter();
        let gone: Vec<_> = ticked
            .filter(|repo| !self.places.contains_key(repo))
            .cloned()
            .collect();
        self.selection.set_all(&gone, false);
        self.list = Some(list);
        self.list_failure = None;
        self.updated_at = Some(now(cx));
        self.read_more(cx);
        cx.emit(BookEvent::Listed);
    }

    /// Abandonne tout ce qui est en route : la session est à refaire.
    pub fn pause(&mut self) {
        self.is_paused = true;
        self.list_reading = None;
        self.is_updating = false;
        self.is_preparing = false;
        for repo in self.queue.abandon() {
            if let Some(row) = self.rows.get_mut(&repo) {
                row.pipelines.renew();
            }
        }
        for row in self.rows.values_mut() {
            row.branches_reading = None;
            row.branches.renew();
        }
    }

    fn interrupt(&mut self, gate: Gate, cx: &mut Context<Self>) {
        self.pause();
        cx.emit(BookEvent::Interrupted(gate));
        cx.notify();
    }

    /// Les dépôts à l'écran ont changé.
    pub fn show(&mut self, repos: Vec<RepoKey>, cx: &mut Context<Self>) {
        let now = now(cx);
        for repo in &repos {
            let row = self.rows.get_mut(repo);
            if let Some(row) = row.filter(|_| !self.on_screen.contains(repo)) {
                row.pipelines.renew_if_old(now);
            }
        }
        self.on_screen = repos;
        self.read_more(cx);
    }

    /// L'heure a passé : relit d'office les lignes à l'écran où ce qui court a pu finir.
    pub fn keep_up(&mut self, cx: &mut Context<Self>) {
        if self.is_paused {
            return;
        }
        let now = now(cx);
        for repo in self.on_screen.clone() {
            let wait = self.row(&repo, cx).and_then(|row| row.rereads_after(now));
            if let (Some(wait), Some(row)) = (wait, self.rows.get_mut(&repo)) {
                row.pipelines.renew_quietly(wait, now);
            }
        }
        self.read_more(cx);
    }

    /// Fait partir ce qui manque, jusqu'au plafond : d'abord ce qu'un lancement attend, puis l'écran, de
    /// haut en bas.
    fn read_more(&mut self, cx: &mut Context<Self>) {
        let awaited = self.selection.repos().iter();
        let awaited = awaited.filter(|_| self.is_preparing);
        let wanted = awaited.chain(&self.on_screen);
        let due: Vec<_> = wanted.filter(|repo| self.is_due(repo)).cloned().collect();
        self.queue.want(due);
        while let Some(repo) = self.queue.take_next() {
            self.read_row(repo, cx);
        }
        let mut ticked = self.selection.repos().iter();
        if self.is_preparing && !ticked.any(|repo| self.is_awaited(repo)) {
            self.is_preparing = false;
            cx.emit(BookEvent::Prepared);
        }
        if self.is_updating && self.list_reading.is_none() && self.queue.is_idle() {
            self.is_updating = false;
        }
    }

    fn is_due(&self, repo: &RepoKey) -> bool {
        let row = self.rows.get(repo);
        self.places.contains_key(repo) && row.is_none_or(|row| row.pipelines.is_due())
    }

    fn is_awaited(&self, repo: &RepoKey) -> bool {
        self.is_due(repo) || self.queue.is_running(repo)
    }

    fn read_row(&mut self, repo: RepoKey, cx: &mut Context<Self>) {
        let Some(branch) = self.row(&repo, cx).map(|row| row.branch.to_owned()) else {
            return;
        };
        let now = now(cx);
        let row = self.rows.entry(repo.clone()).or_default();
        row.pipelines.ask(now);
        let RepoKey { owner, name } = repo.clone();
        let asked = self
            .api
            .ask(cx, move |api| api.workflows(&owner, &name, &branch));
        let key = repo.clone();
        let reading = cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| this.receive_row(&key, answer, cx));
        });
        self.queue.start(repo, reading);
    }

    fn receive_row(
        &mut self,
        repo: &RepoKey,
        answer: Result<WorkflowsBody, ApiFailure>,
        cx: &mut Context<Self>,
    ) {
        // Encore en cours à ce moment-là : elle sera relue avec toutes celles que la pause abandonne.
        if let Some(gate) = answer.as_ref().err().and_then(ApiFailure::gate) {
            return self.interrupt(gate, cx);
        }
        self.queue.finish(repo);
        let answer = answer.map(|body| body.workflows);
        let workflows = answer.iter().flatten();
        let found = workflows.filter_map(|workflow| workflow.latest_run.clone());
        let found: Vec<_> = found.collect();
        self.tracker
            .update(cx, |tracker, cx| tracker.learn(found, cx));
        let now = now(cx);
        if let Some(row) = self.rows.get_mut(repo) {
            row.pipelines.receive(answer, now);
        }
        self.read_more(cx);
        cx.notify();
    }

    /// Relit une ligne qui a échoué.
    pub fn retry(&mut self, repo: &RepoKey, cx: &mut Context<Self>) {
        self.rows.entry(repo.clone()).or_default().pipelines = Default::default();
        self.read_more(cx);
        cx.notify();
    }

    /// Lit les branches d'un dépôt, si on ne les connaît pas ou plus.
    pub fn read_branches(&mut self, repo: &RepoKey, cx: &mut Context<Self>) {
        let now = now(cx);
        let row = self.rows.entry(repo.clone()).or_default();
        row.branches.renew_if_unsure(now);
        if row.branches_reading.is_some() || !row.branches.is_due() {
            return;
        }
        row.branches.ask(now);
        let RepoKey { owner, name } = repo.clone();
        let asked = self.api.ask(cx, move |api| api.branches(&owner, &name));
        let key = repo.clone();
        row.branches_reading = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| this.receive_branches(&key, answer, cx));
        }));
        cx.notify();
    }

    fn receive_branches(
        &mut self,
        repo: &RepoKey,
        answer: Result<BranchesBody, ApiFailure>,
        cx: &mut Context<Self>,
    ) {
        if let Some(gate) = answer.as_ref().err().and_then(ApiFailure::gate) {
            return self.interrupt(gate, cx);
        }
        let now = now(cx);
        if let Some(row) = self.rows.get_mut(repo) {
            row.branches_reading = None;
            row.branches.receive(answer, now);
        }
        cx.notify();
    }

    pub fn pick_branch(&mut self, repo: &RepoKey, branch: &str, cx: &mut Context<Self>) {
        let Some(row) = self.row(repo, cx).filter(|row| row.branch != branch) else {
            return;
        };
        let chosen = (branch != row.repo.default_branch).then(|| branch.to_owned());
        let row = self.rows.entry(repo.clone()).or_default();
        row.branch = chosen;
        // Les exécutions affichées étaient celles de l'autre branche, comme celles en train d'arriver.
        row.pipelines = Default::default();
        self.queue.finish(repo);
        self.reconsider(cx);
    }

    /// Retenu d'une fois sur l'autre.
    pub fn pick_pipeline(&mut self, repo: &RepoKey, workflow_id: u64, cx: &mut Context<Self>) {
        self.memory.update(cx, |memory, cx| {
            let repo = repo.to_string();
            memory.change(
                |kept| {
                    kept.pipelines.insert(repo, workflow_id);
                },
                cx,
            );
        });
        self.reconsider(cx);
    }

    pub fn tick(&mut self, repos: &[RepoKey], is_ticked: bool, cx: &mut Context<Self>) {
        self.selection.set_all(repos, is_ticked);
        self.reconsider(cx);
    }

    pub fn clear_ticks(&mut self, cx: &mut Context<Self>) {
        self.selection = Selection::default();
        self.reconsider(cx);
    }

    /// Ce qui partirait n'est plus ce que la personne avait sous les yeux en demandant de lancer.
    fn reconsider(&mut self, cx: &mut Context<Self>) {
        self.is_preparing = false;
        self.read_more(cx);
        cx.notify();
    }

    /// Lit ce qui manque pour savoir ce qui partira, puis le signale.
    pub fn prepare(&mut self, cx: &mut Context<Self>) {
        let now = now(cx);
        for repo in self.selection.repos() {
            let row = self.rows.entry(repo.clone()).or_default();
            row.pipelines.renew_if_unsure(now);
        }
        self.is_preparing = true;
        self.read_more(cx);
        cx.notify();
    }
}
