//! Ce que la confirmation et les résultats partagent : la fenêtre, ses lignes et ses remarques. De l'une aux
//! autres, rien ne saute.

use gpui_kit::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Pixels, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt,
    component::{
        ActiveTheme, StyledExt,
        dialog::{Dialog, DialogEntrance},
        h_flex,
        label::Label,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px,
};

use crate::{
    run_plan::PlannedRun,
    run_tracker::Signal,
    screens::{
        elements::signal_mark,
        look::{ROW_TEXT, SMALL_TEXT},
    },
};

const WIDTH: Pixels = px(560.);
const ROW_HEIGHT: Pixels = px(48.);
/// Le nom du dépôt se lit en entier tant qu'il en reste autant pour celui du pipeline.
const PIPELINE_WIDTH: Pixels = px(90.);

/// Elle s'ouvre et se ferme d'un coup : ici, seul l'engrenage bouge. Un appui à côté ne la ferme pas : il
/// suit parfois d'un instant celui qui lance, et les résultats partiraient sans avoir été vus.
pub fn calm(dialog: Dialog, cx: &App) -> Dialog {
    dialog
        .w(WIDTH)
        // gpui-kit lui donne le fond de la page : dans le sombre, on ne verrait pas où elle commence.
        .bg(cx.theme().popover)
        .entrance(DialogEntrance::None)
        .close_button(false)
        .overlay_closable(false)
}

/// Un pipeline, sur deux lignes.
pub struct RunRow<'a> {
    pub place: usize,
    pub run: &'a PlannedRun,
    /// Sous le nom : le fichier, ou la branche.
    pub detail: &'a str,
    /// Ce qu'un lecteur d'écran en dit, après le dépôt et le pipeline.
    pub words: String,
}

impl RunRow<'_> {
    /// `aside` occupe la droite.
    pub fn draw(self, aside: impl IntoElement, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let (repo, pipeline) = (&self.run.target.repo, &self.run.workflow_name);
        let name = h_flex()
            .gap_2()
            .child(row_text(repo.clone()).font_medium().truncate())
            .child(
                row_text(pipeline.clone())
                    .flex_1()
                    .min_w(PIPELINE_WIDTH)
                    .truncate(),
            );
        let detail = Label::new(self.detail.to_owned())
            .font_family(theme.mono_font_family.clone())
            .text_size(SMALL_TEXT)
            .text_color(theme.muted_foreground)
            .truncate();
        h_flex()
            .id(("run-line", self.place))
            .role(Role::ListItem)
            .aria_label(format!("{repo}, {pipeline}, {}", self.words))
            .test_support()
            .flex_none()
            .h(ROW_HEIGHT)
            .gap_4()
            .when(self.place > 0, |row| {
                row.border_t_1().border_color(theme.border)
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(name)
                    .child(detail),
            )
            .child(aside)
            .into_any_element()
    }
}

pub fn run_list(
    name: &'static str,
    rows: impl IntoIterator<Item = AnyElement>,
) -> impl IntoElement {
    v_flex()
        .id("run-lines")
        .role(Role::List)
        .aria_label(name)
        .children(rows)
}

/// Ce qu'il faut savoir avant de continuer, en une phrase.
pub fn remark(signal: Signal, text: impl Into<SharedString>, cx: &App) -> AnyElement {
    h_flex()
        .items_start()
        .gap_2()
        .child(div().flex_none().pt(px(2.)).child(signal_mark(signal, cx)))
        .child(row_text(text).flex_1().min_w_0())
        .into_any_element()
}

pub fn row_text(text: impl Into<SharedString>) -> Label {
    Label::new(text).text_size(ROW_TEXT)
}
