//! Les petites pièces communes aux écrans.

use std::time::Duration;

use gpui_kit::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Render,
    RenderOnce, SharedString, Styled, Task, TimedTransformation, Transformation, Window,
    component::{ActiveTheme, StyledExt, label::Label, v_flex},
    div, img,
    prelude::FluentBuilder,
    px, rgb, svg,
};
use jiff::Timestamp;

use crate::{run_tracker::Signal, screens::look::icon};

/// Même lenteur que sur le site (`GEAR_TURN`, `app/ui/brand-mark.ts`).
const TURN: Duration = Duration::from_millis(1600);
/// Assez fluide pour un tour aussi lent, et deux fois moins d'images à dessiner.
const TURN_IMAGES_PER_SECOND: f32 = 30.;
/// En deçà, une attente ne se remarque pas : la montrer ne ferait que clignoter.
const QUICK: Duration = Duration::from_millis(300);
/// Le vide entre le grand engrenage et le bord de sa place : retiré, le logo s'aligne sur le texte.
const GEAR_MARGIN: f32 = 66. / 512.;
/// Au-delà, le dessin complet ; en deçà, sa flèche se lirait « + ».
const SMALL_DRAWING_UP_TO: Pixels = px(32.);

/// Le logo. L'engrenage est le moteur : il tourne quand un pipeline tourne ou quand on attend une
/// réponse, et jamais autrement. Le système d'animation l'arrête sous « réduire les animations ».
pub fn brand_mark(size: Pixels, is_turning: bool, cx: &App) -> impl IntoElement {
    let suffix = if size <= SMALL_DRAWING_UP_TO {
        "-small"
    } else {
        ""
    };
    div()
        .relative()
        .flex_none()
        .size(size)
        .overflow_hidden()
        .child(gear(
            format!("brand/gear{suffix}.svg"),
            size,
            is_turning,
            cx,
        ))
        .child(
            img(format!("brand/core{suffix}.svg"))
                .absolute()
                .inset_0()
                .size(size),
        )
}

fn gear(path: String, size: Pixels, is_turning: bool, cx: &App) -> impl IntoElement {
    let green = if cx.theme().is_dark() {
        rgb(0x22c55e)
    } else {
        rgb(0x16a34a)
    };
    // Le dessin est entouré de vide, et deux fois plus large que sa place. En tournant, le bord d'une image
    // ramasse des points de celle qui est rangée à côté dans la mémoire graphique : ce bord-ci reste hors
    // de la place, donc hors de vue.
    let drawing = svg()
        .debug_selector(|| "gear".to_owned())
        .path(path)
        .absolute()
        .inset(-size / 2.)
        .size(size * 2.)
        .text_color(green);
    if !is_turning {
        return drawing;
    }
    let turn = TimedTransformation::rotation(TURN, Transformation::default());
    drawing.with_timed_transformation(turn.with_max_fps(TURN_IMAGES_PER_SECOND))
}

/// Une attente qui prend toute la place : rien d'abord, puis l'engrenage qui tourne.
pub struct Patience {
    is_shown: bool,
    #[expect(dead_code, reason = "la détruire arrêterait le compte")]
    timer: Task<()>,
}

impl Patience {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUICK).await;
            // Une erreur ici : l'attente est déjà finie.
            let _ = this.update(cx, |this, cx| {
                this.is_shown = true;
                cx.notify();
            });
        });
        Self {
            is_shown: false,
            timer,
        }
    }
}

impl Render for Patience {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .when(self.is_shown, |place| {
                place.child(brand_mark(px(56.), true, cx))
            })
    }
}

/// Un message au milieu de la place disponible : le logo, ce qui se passe, puis ce qu'on peut faire.
/// Tout ce qui précède le travail a cette forme.
#[derive(IntoElement)]
pub struct Page {
    is_waiting: bool,
    title: SharedString,
    text: Option<SharedString>,
    content: Vec<AnyElement>,
}

impl Page {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            is_waiting: false,
            title: title.into(),
            text: None,
            content: Vec::new(),
        }
    }

    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// L'engrenage tourne : on attend quelqu'un.
    pub fn waiting(mut self, is_waiting: bool) -> Self {
        self.is_waiting = is_waiting;
        self
    }
}

impl ParentElement for Page {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.content.extend(elements);
    }
}

impl RenderOnce for Page {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let words = v_flex()
            .gap_1p5()
            .child(Label::new(self.title).text_size(px(17.)).font_semibold())
            .when_some(self.text, |words, text| {
                words.child(Label::new(text).text_color(cx.theme().muted_foreground))
            });
        let size = px(56.);
        let mark = div()
            .ml(-size * GEAR_MARGIN)
            .child(brand_mark(size, self.is_waiting, cx));
        let column = v_flex()
            .w(px(384.))
            .gap_5()
            .child(mark)
            .child(words)
            .children(self.content);
        div()
            .size_full()
            .p_6()
            .flex()
            .items_center()
            .justify_center()
            .child(column)
    }
}

/// L'état d'une exécution, à côté du mot qui le dit.
pub fn signal_mark(signal: Signal, cx: &App) -> AnyElement {
    let size = px(14.);
    let theme = cx.theme();
    let (drawing, color) = match signal {
        Signal::Running => return brand_mark(size, true, cx).into_any_element(),
        Signal::Success => ("circle-check", theme.success),
        Signal::Failed => ("circle-x", theme.danger),
        Signal::Queued => ("clock", theme.info),
        Signal::Attention => ("circle-alert", theme.warning),
        Signal::Neutral => ("circle-slash", theme.muted_foreground),
        Signal::Never => ("circle-dashed", theme.muted_foreground),
    };
    icon(drawing)
        .flex_none()
        .size(size)
        .text_color(color)
        .into_any_element()
}

/// « 1 pipeline », « 3 pipelines ».
pub fn pipelines(count: usize) -> String {
    match count {
        1 => "1 pipeline".to_owned(),
        _ => format!("{count} pipelines"),
    }
}

/// Se dit sous la liste, et dans la confirmation.
pub fn over_limit_text(max_runs: u64) -> String {
    let limit = pipelines(usize::try_from(max_runs).unwrap_or(usize::MAX));
    format!("One run is limited to {limit}. Deselect some repositories.")
}

/// Ce qui n'a pas marché, là où la personne regarde.
pub fn failure_text(text: impl Into<SharedString>, cx: &App) -> Label {
    Label::new(text).text_color(cx.theme().danger)
}

/// En secondes, du plus long au plus court. Mêmes paliers que le site (`STEPS`, `repo-row.ts`).
const AGES: [(i64, &str, &str); 6] = [
    (31_536_000, "year", "years"),
    (2_592_000, "month", "months"),
    (604_800, "week", "weeks"),
    (86_400, "day", "days"),
    (3_600, "h", "h"),
    (60, "min", "min"),
];

/// Depuis combien de temps, en quelques lettres. Un instant à venir vient d'une horloge qui retarde :
/// c'est tout juste.
pub fn ago(then: Timestamp, now: Timestamp) -> String {
    let seconds = now.duration_since(then).as_secs();
    let Some((size, one, many)) = AGES.into_iter().find(|(size, ..)| seconds >= *size) else {
        return "just now".to_owned();
    };
    // Au plus proche, et la moitié vers le bas, comme `Math.round` d'un nombre négatif sur le site.
    let count = (seconds * 2 + size - 1) / (size * 2);
    let unit = if count == 1 { one } else { many };
    format!("{count} {unit} ago")
}

/// Une adresse à ouvrir dans le navigateur. ÉCHEC FERMÉ : toute autre sorte (`file:`, `ssh:`…) ferait
/// démarrer un programme de cet ordinateur, et n'est donc pas proposée.
pub fn web_page(address: &str) -> Option<String> {
    let is_web = ["https://", "http://"]
        .iter()
        .any(|start| address.starts_with(start));
    is_web.then(|| address.to_owned())
}
