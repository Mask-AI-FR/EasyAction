//! Sous le tableau : ce qui est coché, et le bouton qui lance.

use gpui_kit::{
    App, Context, Focusable, IntoElement, ParentElement, Styled, Window,
    component::{
        ActiveTheme, Disableable, StyledExt, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        label::Label,
    },
    prelude::FluentBuilder,
    px,
};

use super::{Repositories, book::Tally};
use crate::screens::{
    confirmation::{self, Question},
    elements::{brand_mark, over_limit_text, pipelines},
    look::{ROW_TEXT, icon},
};

impl Repositories {
    /// Toujours là, à la même hauteur : la liste ne saute pas quand on coche.
    pub(super) fn render_action_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tally = self.book.read(cx).tally(cx);
        let waiting = self.waiting_words(cx);
        let clear = Button::new("clear")
            .ghost()
            .label("Clear")
            .text_size(ROW_TEXT)
            .on_click(cx.listener(|this, _, window, cx| {
                this.book.update(cx, |book, cx| book.clear_ticks(cx));
                // Le bouton disparaît avec ce qu'il efface.
                this.table.focus_handle(cx).focus(window, cx);
            }));
        let run = Button::new("run")
            .primary()
            .text_size(ROW_TEXT)
            .map(|button| match waiting {
                // L'engrenage à la place du dessin, devant les mots.
                Some(words) => button.accessibility_label(words).child(
                    h_flex()
                        .gap_2()
                        .child(brand_mark(px(16.), true, cx))
                        .child(Label::new(words).text_size(ROW_TEXT)),
                ),
                None => button.icon(icon("play")).label(run_label(&tally)),
            })
            .disabled(!self.can_run(&tally, cx))
            .on_click(cx.listener(|this, _, _, cx| this.run(cx)));
        h_flex()
            .flex_none()
            .h(px(48.))
            .pl(px(14.))
            .pr(px(10.))
            .gap_2()
            .text_size(ROW_TEXT)
            .border_t_1()
            .border_color(cx.theme().border)
            .child(tally_words(&tally, self.book.read(cx).max_runs(cx), cx))
            .when(tally.ticked > 0, |bar| bar.child(clear))
            .child(run)
    }

    /// Ce que le bouton attend, le temps qu'il ne réponde plus. Un départ à la fois : le suivant pourrait
    /// relancer ce dont on n'a pas encore la réponse.
    fn waiting_words(&self, cx: &App) -> Option<&'static str> {
        if self.results.read(cx).is_starting() {
            return Some("Starting…");
        }
        let is_preparing = self.book.read(cx).is_preparing();
        is_preparing.then_some("Reading pipelines…")
    }

    fn can_run(&self, tally: &Tally, cx: &App) -> bool {
        let max_runs = self.book.read(cx).max_runs(cx);
        tally.ticked > 0 && !is_over_limit(tally, max_runs) && self.waiting_words(cx).is_none()
    }

    /// Lit ce qui manque, puis pose la question.
    pub fn run(&mut self, cx: &mut Context<Self>) {
        if self.can_run(&self.book.read(cx).tally(cx), cx) {
            self.book.update(cx, |book, cx| book.prepare(cx));
        }
    }

    /// Tout ce qui est coché vient d'être lu : rien ne part sans une confirmation.
    pub(super) fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let book = self.book.read(cx);
        let question = Question {
            plan: book.plan(cx),
            max_runs: book.max_runs(cx),
        };
        // Les résultats d'avant ont pu être rouverts entre-temps.
        window.close_all_dialogs(cx);
        confirmation::open(question, self.results.clone(), window, cx);
    }
}

fn tally_words(tally: &Tally, max_runs: u64, cx: &App) -> impl IntoElement {
    let quiet = cx.theme().muted_foreground;
    let words = h_flex().flex_1().min_w_0().gap_2p5();
    if tally.ticked == 0 {
        let hint = "Select repositories to run their pipelines.";
        return words.child(Label::new(hint).text_color(quiet).truncate());
    }
    let ticked = Label::new(format!("{} selected", tally.ticked))
        .flex_none()
        .font_semibold();
    let words = words.child(ticked);
    if is_over_limit(tally, max_runs) {
        let mark = icon("triangle-alert")
            .flex_none()
            .size(px(14.))
            .text_color(cx.theme().warning);
        let text = Label::new(over_limit_text(max_runs)).min_w_0();
        return words.child(mark).child(text);
    }
    words.when(tally.on_default_branch > 0, |words| {
        let text = format!("{} on the default branch", tally.on_default_branch);
        words.child(Label::new(text).text_color(quiet).truncate())
    })
}

/// Ceux dont on sait qu'ils ne lanceront rien ne comptent pas.
fn is_over_limit(tally: &Tally, max_runs: u64) -> bool {
    (tally.ready + tally.unknown) as u64 > max_runs
}

/// Le nombre seulement s'il est sûr : une ligne pas encore lue peut ne rien lancer.
fn run_label(tally: &Tally) -> String {
    match (tally.unknown, tally.ready) {
        (0, 1..) => format!("Run {}", pipelines(tally.ready)),
        _ => "Run pipelines".to_owned(),
    }
}
