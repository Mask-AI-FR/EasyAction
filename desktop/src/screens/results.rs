//! Ce qui a été lancé d'ici, et où c'en est. Vit autant que le travail : fermer la fenêtre n'arrête rien.

mod line;

use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, IntoElement, ParentElement, Pixels, Styled,
    Task, Window,
    component::{
        ActiveTheme, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        dialog::Dialog,
        h_flex, v_flex,
    },
    prelude::FluentBuilder,
    px,
};

use self::line::{Fate, Group, Line};
use crate::{
    run_plan::{PlannedRun, RepoKey},
    run_tracker::{RunTracker, RunView, Signal},
    screens::{
        elements::{pipelines, signal_mark},
        look::{ROW_TEXT, icon},
        run_dialog::{RunRow, calm, remark, row_text, run_list},
    },
    server_api::{ApiFailure, Gate, ServerApi},
    server_types::{DispatchBody, DispatchOutcome, DispatchRequestBody, DispatchTarget},
};

/// La place du plus long des états : leurs dessins s'alignent d'une ligne à l'autre.
const STATE_WIDTH: Pixels = px(204.);

/// Ces dépôts-là n'attendent plus rien : partis, refusés, ou peut-être partis. Ceux dont on sait que GitHub
/// ne les a pas eus restent à relancer.
pub struct Sent(pub Vec<RepoKey>);

/// Où en est tout ce qui a été lancé, en une phrase.
pub struct Summary {
    pub signal: Signal,
    pub text: String,
}

pub struct Results {
    api: Arc<ServerApi>,
    tracker: Entity<RunTracker>,
    /// Le dernier lancement, puis ce qui courait encore, ou peut-être, quand il est parti.
    lines: Vec<Line>,
    /// Pourquoi rien n'a démarré.
    refusal: Option<String>,
    /// La demande en route. Elle va au bout même si la session finit entre-temps : sa réponse dit ce qui
    /// est parti.
    sending: Option<Task<()>>,
}

impl EventEmitter<Sent> for Results {}
impl EventEmitter<Gate> for Results {}

impl Results {
    pub fn new(api: Arc<ServerApi>, tracker: Entity<RunTracker>, cx: &mut Context<Self>) -> Self {
        cx.observe(&tracker, |_, _, cx| cx.notify()).detach();
        Self {
            api,
            tracker,
            lines: Vec::new(),
            refusal: None,
            sending: None,
        }
    }

    pub fn is_starting(&self) -> bool {
        self.sending.is_some()
    }

    /// Lance, pour de vrai. ÉCHEC FERMÉ : un départ à la fois, et jamais deux envois pour le même.
    pub fn start(&mut self, runs: Vec<PlannedRun>, cx: &mut Context<Self>) {
        if self.is_starting() || runs.is_empty() {
            return;
        }
        let request = DispatchRequestBody {
            targets: runs.iter().map(|run| run.target.clone()).collect(),
        };
        let tracker = self.tracker.read(cx);
        // Un doute s'en va quand le même pipeline repart : la question vient de le rappeler.
        self.lines.retain(|line| {
            let is_again = request.targets.contains(&line.run.target);
            line.is_unfinished(tracker) || (line.is_in_doubt() && !is_again)
        });
        let started = runs.into_iter().map(|run| Line {
            run,
            fate: Fate::Sending,
        });
        self.lines.splice(0..0, started);
        self.refusal = None;
        let asked = self.api.ask(cx, move |api| api.dispatch(&request));
        self.sending = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            // Une erreur ici : la fenêtre s'est fermée entre-temps.
            let _ = this.update(cx, |this, cx| this.receive(answer, cx));
        }));
        cx.notify();
    }

    fn receive(&mut self, answer: Result<DispatchBody, ApiFailure>, cx: &mut Context<Self>) {
        self.sending = None;
        match answer {
            Ok(body) => self.adopt(&body.outcomes, cx),
            Err(failure) => self.give_up(&failure, cx),
        }
        cx.notify();
    }

    fn adopt(&mut self, outcomes: &[DispatchOutcome], cx: &mut Context<Self>) {
        let (mut sent, mut answers) = (Vec::new(), Vec::new());
        for line in sending_lines(&mut self.lines) {
            let target = &line.run.target;
            let outcome = outcomes
                .iter()
                .find(|outcome| target_of(outcome) == Some(target));
            line.fate = Fate::of(outcome);
            answers.extend(outcome.cloned());
            if !matches!(outcome, Some(DispatchOutcome::NotAttempted(_))) {
                sent.push(RepoKey::from(target));
            }
        }
        self.tracker
            .update(cx, |tracker, cx| tracker.follow(&answers, cx));
        cx.emit(Sent(sent));
    }

    /// Personne n'a dit ce qui est parti. ÉCHEC FERMÉ : seul un refus d'EasyActions prouve que rien ne l'est ;
    /// sinon c'est à vérifier, et rien n'est renvoyé.
    fn give_up(&mut self, failure: &ApiFailure, cx: &mut Context<Self>) {
        let fate = if failure.is_certain_refusal() {
            Fate::NotStarted(RunView {
                signal: Signal::Failed,
                label: "Not started",
            })
        } else {
            Fate::Unconfirmed
        };
        let mut repos = Vec::new();
        for line in sending_lines(&mut self.lines) {
            line.fate = fate;
            repos.push(RepoKey::from(&line.run.target));
        }
        if let Some(gate) = failure.gate() {
            cx.emit(gate);
        } else if failure.is_certain_refusal() {
            self.refusal = Some(format!("{}. {}", failure.heading(), failure.advice()));
        } else {
            // Restés cochés, ils repartiraient avec le prochain lancement.
            cx.emit(Sent(repos));
        }
    }

    /// Ceux de ces pipelines dont le dernier départ est resté sans confirmation.
    pub fn in_doubt(&self, runs: &[PlannedRun]) -> Vec<RepoKey> {
        let is_doubt = |run: &&PlannedRun| {
            let mut doubts = self.lines.iter().filter(|line| line.is_in_doubt());
            doubts.any(|line| line.run.target == run.target)
        };
        let doubts = runs.iter().filter(is_doubt);
        doubts.map(|run| RepoKey::from(&run.target)).collect()
    }

    /// `None` tant que rien n'a été lancé.
    pub fn summary(&self, cx: &App) -> Option<Summary> {
        let tracker = self.tracker.read(cx);
        if self.is_starting() {
            let is_sending = |line: &&Line| matches!(line.fate, Fate::Sending);
            let count = self.lines.iter().filter(is_sending).count();
            return Some(Summary {
                signal: Signal::Running,
                text: format!("Starting {}…", pipelines(count)),
            });
        }
        let count_of = |group| {
            let lines = self.lines.iter();
            lines.filter(|line| line.group(tracker) == group).count()
        };
        let counts = Group::ALL.map(|group| (group, count_of(group)));
        let mut counts = counts.into_iter().filter(|(_, count)| *count > 0);
        let (first, count) = counts.next()?;
        let others: Vec<_> = counts
            .map(|(group, count)| format!(", {count} {}", group.words()))
            .collect();
        let text = if first == Group::NotStarted && others.is_empty() {
            "Nothing was started".to_owned()
        } else {
            let first = format!("{} {}", pipelines(count), first.words());
            format!("{first}{}", others.concat())
        };
        Some(Summary {
            signal: first.signal(),
            text,
        })
    }

    fn remarks(&self, cx: &App) -> Vec<AnyElement> {
        let doubts = self.lines.iter().filter(|line| line.is_in_doubt());
        let doubt = match doubts.count() {
            0 => None,
            1 => Some(
                "1 start was not confirmed. Check GitHub before running it again: it may already be \
                 running."
                    .to_owned(),
            ),
            count => Some(format!(
                "{count} starts were not confirmed. Check GitHub before running them again: they may \
                 already be running."
            )),
        };
        let refusal = self.refusal.clone();
        let refusal = refusal.map(|text| remark(Signal::Failed, text, cx));
        let doubt = doubt.map(|text| remark(Signal::Attention, text, cx));
        refusal.into_iter().chain(doubt).collect()
    }

    fn rows(&self, cx: &App) -> Vec<AnyElement> {
        let tracker = self.tracker.read(cx);
        let rows = self.lines.iter().enumerate();
        rows.map(|(place, line)| {
            let branch = &line.run.target.r#ref;
            let state = line.state(tracker);
            let row = RunRow {
                place,
                run: &line.run,
                detail: branch,
                words: format!("{branch}, {}", state.label),
            };
            let page = line.page(tracker).map(|page| {
                let name = format!("Open {} on GitHub", line.run.target.repo);
                Button::new(("open-run", place))
                    .ghost()
                    .small()
                    .icon(icon("arrow-up-right"))
                    .tooltip("Open on GitHub")
                    .accessibility_label(name)
                    .on_click(move |_, _, cx| cx.open_url(&page))
            });
            let aside = h_flex()
                .flex_none()
                .gap_2()
                .child(state_words(state, cx))
                .children(page);
            row.draw(aside, cx)
        })
        .collect()
    }
}

fn sending_lines(lines: &mut [Line]) -> impl Iterator<Item = &mut Line> {
    let is_sending = |line: &&mut Line| matches!(line.fate, Fate::Sending);
    lines.iter_mut().filter(is_sending)
}

fn target_of(outcome: &DispatchOutcome) -> Option<&DispatchTarget> {
    match outcome {
        DispatchOutcome::Dispatched(outcome) => Some(&outcome.target),
        DispatchOutcome::Rejected(outcome) => Some(&outcome.target),
        DispatchOutcome::NotAttempted(outcome) => Some(&outcome.target),
        DispatchOutcome::Unknown(outcome) => Some(&outcome.target),
        DispatchOutcome::Unrecognized => None,
    }
}

fn state_words(state: RunView, cx: &App) -> impl IntoElement {
    let color = match state.signal {
        Signal::Failed => cx.theme().danger,
        _ => cx.theme().foreground,
    };
    h_flex()
        .w(STATE_WIDTH)
        .gap_1p5()
        .child(signal_mark(state.signal, cx))
        .child(row_text(state.label).text_color(color).truncate())
}

/// Depuis la barre du bas.
pub fn open(results: &Entity<Results>, window: &mut Window, cx: &mut App) {
    let results = results.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        fill(&results, calm(dialog, cx), cx)
    });
}

/// Ce que la fenêtre montre à cet instant, qu'on vienne de confirmer ou de la barre du bas.
pub fn fill(results: &Entity<Results>, dialog: Dialog, cx: &App) -> Dialog {
    let view = results.read(cx);
    let Some(summary) = view.summary(cx) else {
        return dialog;
    };
    let close = Button::new("close-results")
        .outline()
        .label("Close")
        .text_size(ROW_TEXT)
        .on_click(|event, window, cx| {
            // Il est là où était le bouton qui lance : la fin d'un double clic fermerait la fenêtre à peine
            // apparue.
            if event.click_count() < 2 {
                window.close_dialog(cx);
            }
        });
    let is_running = summary.signal == Signal::Running && !view.is_starting();
    let hint = row_text("Pipelines keep running when you close this window.")
        .text_color(cx.theme().muted_foreground);
    dialog
        .title(summary.text)
        .child(
            v_flex()
                .gap_2()
                .children(view.remarks(cx))
                .child(run_list("Started pipelines", view.rows(cx))),
        )
        .footer(
            h_flex()
                .justify_end()
                .gap_4()
                .when(is_running, |footer| footer.child(hint.flex_1().min_w_0()))
                .child(close),
        )
        // `Entrée` a peut-être confirmé : tenue enfoncée, elle fermerait ce qu'elle vient d'ouvrir.
        .on_ok(|_, _, _| false)
}
