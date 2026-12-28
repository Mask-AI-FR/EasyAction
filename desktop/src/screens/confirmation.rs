//! La dernière question avant de lancer : tout ce qui partira, et ce qui ne partira pas. Une fois confirmée,
//! la même fenêtre montre ce que ça donne, à la même place : un deuxième appui n'y trouve plus le bouton.

use std::{mem, time::Duration};

use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, IntoElement, ParentElement, Styled,
    Task, Window,
    component::{
        ActiveTheme, Disableable, WindowExt,
        button::{Button, ButtonVariants},
        dialog::Dialog,
        h_flex,
        input::{Input, InputState},
        label::Label,
        v_flex,
    },
    prelude::FluentBuilder,
    px,
};

use crate::{
    run_plan::{PlannedRun, RepoKey, RunPlan},
    run_tracker::Signal,
    screens::{
        elements::{over_limit_text, pipelines, signal_mark},
        look::{ROW_TEXT, SMALL_TEXT, icon},
        results::{self, Results},
        run_dialog::{RunRow, calm, remark, row_text, run_list},
    },
};

/// Le temps de voir la question. Elle s'ouvre parfois sous la souris : le deuxième clic d'un double clic, ou
/// un clic destiné à la liste, y répondrait avant qu'on l'ait lue.
const TIME_TO_SEE: Duration = Duration::from_secs(1);

pub struct Question {
    pub plan: RunPlan,
    /// Au plus, en une fois (`dispatchMaxTargets`).
    pub max_runs: u64,
}

struct Confirmation {
    question: Question,
    results: Entity<Results>,
    /// Le nom de l'organisation, à écrire quand une branche par défaut est en jeu.
    name: Entity<InputState>,
    is_confirmed: bool,
    /// Elle est à l'écran depuis assez longtemps pour qu'un clic y réponde.
    is_seen: bool,
    #[expect(dead_code, reason = "la détruire laisserait le bouton éteint")]
    timer: Task<()>,
}

/// Dès la première image, gpui-kit donne le clavier au champ du nom ; s'il n'y en a pas, au premier bouton,
/// qui annule.
pub fn open(question: Question, results: Entity<Results>, window: &mut Window, cx: &mut App) {
    let confirmation = cx.new(|cx| Confirmation::new(question, results, window, cx));
    window.open_dialog(cx, move |dialog, window, cx| {
        Confirmation::fill(&confirmation, calm(dialog, cx), window, cx)
    });
}

impl Confirmation {
    fn new(
        question: Question,
        results: Entity<Results>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TIME_TO_SEE).await;
            // Une erreur ici : on a déjà fermé la question.
            let _ = this.update(cx, |this, cx| {
                this.is_seen = true;
                cx.notify();
            });
        });
        Self {
            question,
            results,
            name: cx.new(|cx| InputState::new(window, cx)),
            is_confirmed: false,
            is_seen: false,
            timer,
        }
    }

    /// Celui de GitHub, à la lettre près.
    fn asked_name(&self) -> Option<&str> {
        let plan = &self.question.plan;
        let risky = plan.runs.iter().find(|run| run.is_on_default_branch)?;
        Some(&risky.target.owner)
    }

    /// ÉCHEC FERMÉ : écrire le nom prouve qu'on a lu la question. Sans nom à écrire, il faut au moins avoir
    /// eu le temps de la voir.
    fn can_start(&self, cx: &App) -> bool {
        let plan = &self.question.plan;
        let is_read = match self.asked_name() {
            Some(name) => self.name.read(cx).value() == name,
            None => self.is_seen,
        };
        is_read && !plan.runs.is_empty() && !plan.is_over_limit
    }

    /// ÉCHEC FERMÉ : ce qui part quitte la question. Le deuxième appui d'un double clic trouve encore le
    /// bouton, sur la même image, mais plus rien à lancer.
    fn confirm(&mut self, cx: &mut Context<Self>) {
        if !self.can_start(cx) {
            return;
        }
        self.is_confirmed = true;
        let runs = mem::take(&mut self.question.plan.runs);
        self.results
            .update(cx, |results, cx| results.start(runs, cx));
        cx.notify();
    }

    /// Ce que la fenêtre montre à cet instant.
    fn fill(this: &Entity<Self>, dialog: Dialog, window: &mut Window, cx: &mut App) -> Dialog {
        let view = this.read(cx);
        if view.is_confirmed {
            return results::fill(&view.results, dialog, cx);
        }
        let plan = &view.question.plan;
        let is_name_asked = view.asked_name().is_some();
        let title = match plan.runs.len() {
            0 => "Nothing to run".to_owned(),
            count => format!("Run {}?", pipelines(count)),
        };
        let confirm = || window.listener_for(this, |this, _: &ClickEvent, _, cx| this.confirm(cx));
        let enter = confirm();
        let list = (!plan.runs.is_empty()).then(|| run_list("Pipelines to run", view.rows(cx)));
        dialog
            .title(title)
            .child(
                v_flex()
                    .gap_2()
                    .children(view.doubts(cx))
                    .children(view.what_does_not_start(cx))
                    .children(list),
            )
            .footer(view.footer(confirm(), cx))
            .on_ok(move |event, window, cx| {
                // `Entrée` ne lance que ce qu'on vient d'écrire. Sans nom à écrire, une touche tenue
                // enfoncée répondrait à la question avant même qu'on la voie.
                if is_name_asked {
                    enter(event, window, cx);
                }
                false
            })
    }

    fn rows(&self, cx: &App) -> Vec<AnyElement> {
        let rows = self.question.plan.runs.iter().enumerate();
        rows.map(|(place, run)| {
            let (path, branch) = (&run.workflow_path, &run.target.r#ref);
            let risk = if run.is_on_default_branch {
                ", default branch"
            } else {
                ""
            };
            let row = RunRow {
                place,
                run,
                detail: path,
                words: format!("{path}, {branch}{risk}"),
            };
            row.draw(branch_of(run, cx), cx)
        })
        .collect()
    }

    /// Ce qui tourne peut-être déjà ne repart pas sans que la personne le sache.
    fn doubts(&self, cx: &App) -> Option<AnyElement> {
        let repos = self.results.read(cx).in_doubt(&self.question.plan.runs);
        let names = names_of(&repos);
        let text = match repos.len() {
            0 => return None,
            1 => format!(
                "The last start in {names} was not confirmed. Check GitHub before running it again: it \
                 may already be running."
            ),
            _ => format!(
                "The last starts in {names} were not confirmed. Check GitHub before running them again: \
                 they may already be running."
            ),
        };
        Some(remark(Signal::Attention, text, cx))
    }

    fn what_does_not_start(&self, cx: &App) -> Vec<AnyElement> {
        let Question { plan, max_runs } = &self.question;
        let warn = |text: String| remark(Signal::Attention, text, cx);
        let mut remarks = Vec::new();
        if plan.is_over_limit {
            remarks.push(warn(over_limit_text(*max_runs)));
        }
        if !plan.unchosen.is_empty() {
            let repos = names_of(&plan.unchosen);
            remarks.push(warn(format!(
                "Several pipelines exist in {repos} and none is chosen. Nothing starts there: choose \
                 one in its row."
            )));
        }
        if !plan.unreadable.is_empty() {
            let repos = names_of(&plan.unreadable);
            remarks.push(warn(format!(
                "Pipelines could not be read for {repos}. Nothing starts there."
            )));
        }
        if !plan.empty.is_empty() {
            let text = format!("No pipeline to run in {}.", names_of(&plan.empty));
            remarks.push(remark(Signal::Neutral, text, cx));
        }
        remarks
    }

    /// Toujours à l'écran, même quand la liste défile.
    fn footer(
        &self,
        start: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> impl IntoElement {
        let runs = self.question.plan.runs.len();
        let cancel = Button::new("cancel")
            .outline()
            .label(if runs == 0 { "Close" } else { "Cancel" })
            .text_size(ROW_TEXT)
            .on_click(|_, window, cx| window.close_dialog(cx));
        let start = Button::new("start")
            .label(format!("Run {}", pipelines(runs)))
            .text_size(ROW_TEXT)
            .icon(icon("play"))
            .disabled(!self.can_start(cx))
            .on_click(start);
        let buttons = h_flex().justify_end().gap_2();
        let Some(name) = self.asked_name() else {
            let buttons = buttons.child(cancel);
            return buttons.when(runs > 0, |buttons| buttons.child(start.primary()));
        };
        let label = format!("Type {name} to confirm");
        let field = Input::new(&self.name)
            .aria_label(label.clone())
            .text_size(ROW_TEXT)
            .flex_1();
        v_flex()
            .w_full()
            .gap_2()
            .child(self.risk(cx))
            .child(row_text(label).text_color(cx.theme().muted_foreground))
            .child(buttons.child(field).child(cancel).child(start.danger()))
    }

    fn risk(&self, cx: &App) -> AnyElement {
        let count = self.question.plan.default_branch_count();
        let verb = if count == 1 { "runs" } else { "run" };
        let text = format!(
            "{} {verb} on a default branch, which often deploys to production.",
            pipelines(count)
        );
        remark(Signal::Attention, text, cx)
    }
}

fn branch_of(run: &PlannedRun, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let branch = Label::new(run.target.r#ref.clone())
        .font_family(theme.mono_font_family.clone())
        .text_size(SMALL_TEXT)
        .truncate();
    let risk = h_flex()
        .gap_1()
        .child(signal_mark(Signal::Attention, cx))
        .child(
            Label::new("Default branch")
                .text_size(SMALL_TEXT)
                .text_color(theme.muted_foreground),
        );
    v_flex()
        .flex_none()
        .max_w(px(200.))
        .items_end()
        .gap_0p5()
        .child(branch)
        .when(run.is_on_default_branch, |aside| aside.child(risk))
}

/// « api and web », « api, web, docs and 4 more ».
fn names_of(repos: &[RepoKey]) -> String {
    const SHOWN: usize = 3;
    let names: Vec<_> = repos.iter().map(|repo| repo.name.as_str()).collect();
    match names.as_slice() {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [first @ .., last] if names.len() <= SHOWN => format!("{} and {last}", first.join(", ")),
        _ => format!(
            "{} and {} more",
            names[..SHOWN].join(", "),
            names.len() - SHOWN
        ),
    }
}
