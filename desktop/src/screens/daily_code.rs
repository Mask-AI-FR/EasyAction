//! Le code du jour, sans lequel rien ne se lit ni ne se lance (`server/middleware/secondFactor.ts`).

use std::sync::Arc;

use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, Styled, Task, Window,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState, OtpEvent, OtpInput, OtpState},
        label::Label,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
};

use crate::{
    screens::elements::{Page, failure_text},
    server_api::{ApiFailure, Gate, ServerApi},
    server_types::{
        SecondFactorState, SessionBody, VerifyRequest, VerifyRequestCode, VerifyRequestRecoveryCode,
    },
};

const CODE_LENGTH: usize = 6;
/// En deçà, ce n'est pas un code de secours : ne pas dépenser un essai (`app/pages/two-factor.ts`).
const SHORTEST_RECOVERY_CODE: usize = 10;

pub enum DailyCodeEvent {
    /// Le code est bon : l'API porte une session neuve.
    Passed,
    /// La session, relue après la mise en place sur le site.
    SessionRead(SessionBody),
    SessionEnded,
}

#[derive(Clone, Copy)]
enum Way {
    /// Les six chiffres de l'application d'authentification.
    Authenticator,
    RecoveryCode,
    /// Pas encore d'application d'authentification : elle se met en place sur le site.
    Setup,
}

pub struct DailyCodeScreen {
    api: Arc<ServerApi>,
    way: Way,
    code: Entity<OtpState>,
    recovery_code: Entity<InputState>,
    setup_focus: FocusHandle,
    failure: Option<String>,
    /// La demande en cours. La détruire oublie sa réponse.
    asking: Option<Task<()>>,
}

impl EventEmitter<DailyCodeEvent> for DailyCodeScreen {}

impl Focusable for DailyCodeScreen {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.way {
            Way::Authenticator => self.code.focus_handle(cx),
            Way::RecoveryCode => self.recovery_code.focus_handle(cx),
            Way::Setup => self.setup_focus.clone(),
        }
    }
}

impl DailyCodeScreen {
    pub fn new(
        api: Arc<ServerApi>,
        session: &SessionBody,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let code = cx.new(|cx| OtpState::new(CODE_LENGTH, window, cx));
        let recovery_code = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&code, window, |this, _, event: &OtpEvent, window, cx| {
            if matches!(event, OtpEvent::Complete) {
                this.send_code(window, cx);
            }
        })
        .detach();
        let on_recovery_code = |this: &mut Self,
                                _: &Entity<InputState>,
                                event: &InputEvent,
                                window: &mut Window,
                                cx: &mut Context<Self>| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.send_recovery_code(window, cx);
            }
        };
        cx.subscribe_in(&recovery_code, window, on_recovery_code)
            .detach();
        let way = match session.second_factor {
            SecondFactorState::Setup => Way::Setup,
            _ => Way::Authenticator,
        };
        Self {
            api,
            way,
            code,
            recovery_code,
            setup_focus: cx.focus_handle(),
            failure: None,
            asking: None,
        }
    }

    fn use_way(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        self.way = way;
        self.failure = None;
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Le champ à six cases ne sait pas coller. Or un gestionnaire de mots de passe donne le code par le
    /// presse-papiers, et les applications l'écrivent souvent en deux groupes de trois.
    fn paste(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key != "v" || !event.keystroke.modifiers.secondary(cx) {
            return;
        }
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        let digits = |text: String| {
            text.chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
        };
        let code = copied.map(digits).unwrap_or_default();
        if code.len() == CODE_LENGTH {
            self.code
                .update(cx, |field, cx| field.set_value(code, window, cx));
            self.send_code(window, cx);
        }
    }

    fn send_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.code.read(cx).value().to_string();
        self.verify(VerifyRequest::Code(VerifyRequestCode { code }), window, cx);
    }

    fn send_recovery_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let recovery_code = self.recovery_code.read(cx).value().trim().to_owned();
        if recovery_code.len() >= SHORTEST_RECOVERY_CODE {
            let request = VerifyRequestRecoveryCode { recovery_code };
            self.verify(VerifyRequest::RecoveryCode(request), window, cx);
        }
    }

    fn verify(&mut self, request: VerifyRequest, window: &mut Window, cx: &mut Context<Self>) {
        let question = move |api: &ServerApi| api.verify(&request).map(|()| DailyCodeEvent::Passed);
        self.ask(question, window, cx);
    }

    fn check_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = |api: &ServerApi| api.session().map(DailyCodeEvent::SessionRead);
        self.ask(question, window, cx);
    }

    fn ask(
        &mut self,
        question: impl FnOnce(&ServerApi) -> Result<DailyCodeEvent, ApiFailure> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.asking.is_some() {
            return;
        }
        self.failure = None;
        let answering = self.api.ask(cx, question);
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = answering.await;
            // Une erreur ici : la fenêtre s'est fermée entre-temps.
            let _ = this.update_in(cx, |this, window, cx| this.receive(answer, window, cx));
        }));
        cx.notify();
    }

    fn receive(
        &mut self,
        answer: Result<DailyCodeEvent, ApiFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok(DailyCodeEvent::SessionRead(session))
                if session.second_factor == SecondFactorState::Setup =>
            {
                let reason = "EasyActions does not see it yet. Finish the setup on the website, then \
                              try again.";
                self.refuse(reason.to_owned(), window, cx);
            }
            // L'écran continue d'attendre : l'entrée le remplace dès qu'elle sait où en est la session.
            Ok(event) => cx.emit(event),
            Err(failure) if failure.gate() == Some(Gate::SignIn) => {
                cx.emit(DailyCodeEvent::SessionEnded);
            }
            Err(failure) => {
                let reason = format!("{}. {}", failure.heading(), failure.advice());
                self.refuse(reason, window, cx);
            }
        }
    }

    /// Un code ne sert qu'une fois : le champ se vide, prêt pour le suivant. Un code de secours reste, on
    /// y corrige sa faute de frappe.
    fn refuse(&mut self, reason: String, window: &mut Window, cx: &mut Context<Self>) {
        self.asking = None;
        self.failure = Some(reason);
        self.code
            .update(cx, |code, cx| code.set_value("", window, cx));
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn render_code(&self, cx: &mut Context<Self>) -> Page {
        let is_asking = self.asking.is_some();
        let field = div()
            .on_key_down(cx.listener(Self::paste))
            .child(OtpInput::new(&self.code).large().disabled(is_asking));
        let other_way = Button::new("use-recovery-code")
            .link()
            .label("Lost your phone? Use a recovery code")
            .disabled(is_asking)
            .on_click(cx.listener(|this, _, window, cx| {
                this.use_way(Way::RecoveryCode, window, cx);
            }));
        Page::new("Enter today's code")
            .text("Open your authenticator app and type the 6-digit code shown for EasyActions.")
            .waiting(is_asking)
            .child(self.form(field, cx).child(other_way))
    }

    fn render_recovery_code(&self, cx: &mut Context<Self>) -> Page {
        let is_asking = self.asking.is_some();
        let verify = Button::new("verify")
            .primary()
            .label("Verify")
            .disabled(is_asking)
            .on_click(cx.listener(|this, _, window, cx| this.send_recovery_code(window, cx)));
        let input = Input::new(&self.recovery_code)
            .aria_label("Recovery code")
            .disabled(is_asking)
            .font_family(cx.theme().mono_font_family.clone());
        let field = v_flex()
            .w_full()
            .gap_1p5()
            .child(Label::new("Recovery code").text_color(cx.theme().muted_foreground))
            .child(h_flex().gap_2().child(input).child(verify));
        let other_way = Button::new("use-app-code")
            .link()
            .label("Use the code from my app")
            .disabled(is_asking)
            .on_click(cx.listener(|this, _, window, cx| {
                this.use_way(Way::Authenticator, window, cx);
            }));
        Page::new("Enter a recovery code")
            .text("You saved these codes when you set up your authenticator app. Each one works once.")
            .waiting(is_asking)
            .child(self.form(field, cx).child(other_way))
    }

    fn render_setup(&self, cx: &mut Context<Self>) -> Page {
        let is_asking = self.asking.is_some();
        let page = self.api.address().page("/two-factor");
        let open = Button::new("open-website")
            .primary()
            .label("Open the website")
            .track_focus(&self.setup_focus)
            .on_click(move |_, _, cx| cx.open_url(&page));
        let done = Button::new("setup-done")
            .outline()
            .label("I have set it up")
            .disabled(is_asking)
            .on_click(cx.listener(|this, _, window, cx| this.check_setup(window, cx)));
        Page::new("Protect your account")
            .text(
                "Once a day, EasyActions asks for a 6-digit code from an authenticator app on your \
                 phone. Set it up on the website: it takes a minute.",
            )
            .waiting(is_asking)
            .child(self.form(h_flex().gap_2().child(open).child(done), cx))
    }

    /// Ce qu'on remplit, puis ce qui n'a pas marché.
    fn form(&self, field: impl IntoElement, cx: &App) -> gpui_kit::Div {
        v_flex()
            .gap_3()
            .items_start()
            .child(field)
            .when_some(self.failure.clone(), |form, failure| {
                form.child(failure_text(failure, cx))
            })
    }
}

impl Render for DailyCodeScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.way {
            Way::Authenticator => self.render_code(cx),
            Way::RecoveryCode => self.render_recovery_code(cx),
            Way::Setup => self.render_setup(cx),
        }
    }
}
