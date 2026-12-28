//! Tout ce qui précède le travail : joindre le serveur, se connecter, donner le code du jour.

use std::{mem, rc::Rc, sync::Arc, time::Duration};

use gpui_kit::{
    AnyElement, AppContext, Context, Entity, EventEmitter, Focusable, IntoElement, ParentElement,
    Render, Styled, Task, Window,
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        label::Label,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
};

use crate::{
    screens::{
        daily_code::{DailyCodeEvent, DailyCodeScreen},
        elements::{Page, Patience, failure_text},
        look::SMALL_TEXT,
        notice::server_notice,
        sign_in::{SignInScreen, SignedIn},
        sign_out::{SignOut, SignedOut},
    },
    server_api::{ApiFailure, Gate, ServerApi},
    server_types::{LoginErrorCode, SecondFactorState, SessionBody},
    sign_in::{SecretStore, SignInFailure},
};

/// Le système demande sans doute son mot de passe, peut-être derrière une autre fenêtre.
const UNLOCKING: Duration = Duration::from_secs(5);
/// Le stockage de secrets ne répondra plus : on se passe de lui.
const GIVING_UP: Duration = Duration::from_secs(60);

pub enum EntranceEvent {
    /// La connexion et le code du jour sont en règle.
    Opened(SessionBody),
    /// Le serveur a fermé la session, ou il n'y en avait pas.
    SessionEnded,
    /// La personne s'est déconnectée.
    SignedOut,
}

enum Step {
    Waiting(Entity<Patience>),
    StorageLocked,
    Notice(ApiFailure),
    SignIn(Entity<SignInScreen>),
    DailyCode {
        screen: Entity<DailyCodeScreen>,
        login: String,
    },
}

pub struct Entrance {
    api: Arc<ServerApi>,
    secrets: Rc<dyn SecretStore>,
    sign_out: Entity<SignOut>,
    step: Step,
    /// La réponse qu'on attend, et la fin de la patience. Les détruire les abandonne.
    waiting: Vec<Task<()>>,
    /// Le dernier rangement demandé au stockage de secrets.
    keeping: Task<()>,
    is_session_kept: bool,
}

impl EventEmitter<EntranceEvent> for Entrance {}

impl Entrance {
    pub fn new(
        api: Arc<ServerApi>,
        secrets: Rc<dyn SecretStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sign_out = cx.new(|_| SignOut::new(api.clone()));
        cx.observe(&sign_out, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&sign_out, window, |this, _, _: &SignedOut, window, cx| {
            this.keep_session(cx);
            this.ask_sign_in(None, window, cx);
            cx.emit(EntranceEvent::SignedOut);
        })
        .detach();
        let mut this = Self {
            api,
            secrets,
            sign_out,
            step: Step::Waiting(cx.new(Patience::new)),
            waiting: Vec::new(),
            keeping: Task::ready(()),
            is_session_kept: true,
        };
        this.read_secret(window, cx);
        this
    }

    pub fn sign_out(&self) -> &Entity<SignOut> {
        &self.sign_out
    }

    /// `false` : ce système ne garde pas les secrets, la connexion sera redemandée au prochain lancement.
    pub fn is_session_kept(&self) -> bool {
        self.is_session_kept
    }

    /// Le travail a rencontré une porte fermée.
    pub fn reopen(&mut self, gate: Gate, window: &mut Window, cx: &mut Context<Self>) {
        match gate {
            Gate::SignIn => self.end_session(window, cx),
            Gate::DailyCode => self.retry(window, cx),
        }
    }

    fn read_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.secrets.read(self.api.address(), cx);
        let answer = cx.spawn_in(window, async move |this, cx| {
            // ÉCHEC OUVERT : sans stockage de secrets, il faut seulement se connecter à chaque lancement.
            let cookie = reading.await.ok().flatten();
            // Une erreur de mise à jour, ici et plus bas : la fenêtre s'est fermée entre-temps.
            let _ = this.update_in(cx, |this, window, cx| this.start(cookie, window, cx));
        });
        let patience = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(UNLOCKING).await;
            let _ = this.update(cx, |this, cx| this.show(Step::StorageLocked, cx));
            cx.background_executor().timer(GIVING_UP - UNLOCKING).await;
            let _ = this.update_in(cx, |this, window, cx| this.start(None, window, cx));
        });
        self.waiting = vec![answer, patience];
    }

    fn start(&mut self, cookie: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.api.use_cookie(cookie);
        match self.step {
            // La même attente continue, sans repartir de rien.
            Step::Waiting(_) => self.read_session(window, cx),
            _ => self.retry(window, cx),
        }
    }

    fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Step::Waiting(cx.new(Patience::new)), cx);
        self.read_session(window, cx);
    }

    fn show(&mut self, step: Step, cx: &mut Context<Self>) {
        self.step = step;
        cx.notify();
    }

    /// Demande au serveur où en est la session. L'écran en place y reste jusqu'à la réponse.
    fn read_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.api.ask(cx, |api| api.session());
        self.waiting = vec![cx.spawn_in(window, async move |this, cx| {
            let answer = reading.await;
            let _ = this.update_in(cx, |this, window, cx| this.receive(answer, window, cx));
        })];
    }

    fn receive(
        &mut self,
        answer: Result<SessionBody, ApiFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.waiting.clear();
        match answer {
            Ok(session) if session.second_factor == SecondFactorState::Verified => {
                cx.emit(EntranceEvent::Opened(session));
            }
            // ÉCHEC FERMÉ : un état que cette version ne connaît pas demande aussi le code.
            Ok(session) => self.ask_code(session, window, cx),
            Err(failure) if failure.gate() == Some(Gate::SignIn) => self.end_session(window, cx),
            Err(failure) => self.show(Step::Notice(failure), cx),
        }
    }

    fn end_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_open = self.api.cookie().is_some();
        if was_open {
            self.api.use_cookie(None);
            self.keep_session(cx);
        }
        let reason = was_open.then_some(SignInFailure::Refused(LoginErrorCode::Ended));
        self.ask_sign_in(reason, window, cx);
        cx.emit(EntranceEvent::SessionEnded);
    }

    fn ask_sign_in(
        &mut self,
        reason: Option<SignInFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.waiting.clear();
        self.sign_out.update(cx, |sign_out, _| sign_out.forget());
        let screen = cx.new(|cx| SignInScreen::new(self.api.clone(), reason, cx));
        cx.subscribe_in(&screen, window, |this, _, _: &SignedIn, window, cx| {
            this.keep_session(cx);
            this.read_session(window, cx);
        })
        .detach();
        screen.focus_handle(cx).focus(window, cx);
        self.show(Step::SignIn(screen), cx);
    }

    fn ask_code(&mut self, session: SessionBody, window: &mut Window, cx: &mut Context<Self>) {
        let screen = cx.new(|cx| DailyCodeScreen::new(self.api.clone(), &session, window, cx));
        cx.subscribe_in(&screen, window, |this, _, event, window, cx| match event {
            DailyCodeEvent::Passed => {
                this.keep_session(cx);
                this.read_session(window, cx);
            }
            DailyCodeEvent::SessionRead(session) => this.receive(Ok(session.clone()), window, cx),
            DailyCodeEvent::SessionEnded => this.end_session(window, cx),
        })
        .detach();
        screen.focus_handle(cx).focus(window, cx);
        let login = session.user.login;
        self.show(Step::DailyCode { screen, login }, cx);
    }

    /// Met le stockage de secrets d'accord avec l'API : sa session, ou rien. Chaque rangement attend le
    /// précédent, pour qu'une session fermée ne soit pas réécrite par un rangement en retard.
    ///
    /// ÉCHEC OUVERT : une session qu'on n'a pas pu garder sera redemandée, et l'écran le dit. Une session
    /// qu'on n'a pas pu effacer n'ouvre plus rien : le serveur l'a fermée.
    fn keep_session(&mut self, cx: &mut Context<Self>) {
        let before = mem::replace(&mut self.keeping, Task::ready(()));
        self.keeping = cx.spawn(async move |this, cx| {
            before.await;
            let order = this.update(cx, |this, cx| {
                let server = this.api.address();
                let cookie = this.api.cookie();
                let keeping = match &cookie {
                    Some(cookie) => this.secrets.write(server, cookie, cx),
                    None => this.secrets.delete(server, cx),
                };
                (keeping, cookie.is_some())
            });
            let Ok((keeping, is_open)) = order else {
                return;
            };
            let is_done = keeping.await.is_ok();
            let _ = this.update(cx, |this, cx| {
                this.is_session_kept = is_done || !is_open;
                cx.notify();
            });
        });
    }

    fn render_storage_locked(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let sign_in = Button::new("sign-in-instead")
            .outline()
            .label("Sign in instead")
            .on_click(cx.listener(|this, _, window, cx| this.start(None, window, cx)));
        Page::new("Waiting for your computer's secret storage")
            .text("Your sign-in is kept there. Your system may be asking for its password.")
            .waiting(true)
            .child(h_flex().child(sign_in))
    }

    /// Qui donne le code, et le moyen de ne pas être cette personne.
    fn render_account(&self, login: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let sign_out = self.sign_out.read(cx);
        let failure = sign_out.failure();
        let button = Button::new("sign-out")
            .link()
            .small()
            .label("Sign out")
            .disabled(sign_out.is_sending())
            .on_click(cx.listener(|this, _, _, cx| this.sign_out.update(cx, SignOut::start)));
        let who = Label::new(format!("Signed in with GitHub as {login}"))
            .text_size(SMALL_TEXT)
            .text_color(cx.theme().muted_foreground);
        v_flex()
            .items_center()
            .gap_1()
            .pb_4()
            .when_some(failure, |account, failure| {
                account.child(failure_text(failure, cx))
            })
            .child(h_flex().gap_2().child(who).child(button))
    }

    fn render_step(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.step {
            Step::Waiting(patience) => patience.clone().into_any_element(),
            Step::StorageLocked => self.render_storage_locked(cx).into_any_element(),
            Step::Notice(failure) => {
                let retry = cx.listener(|this, _, window, cx| this.retry(window, cx));
                server_notice(failure, self.api.address(), retry).into_any_element()
            }
            Step::SignIn(screen) => screen.clone().into_any_element(),
            Step::DailyCode { screen, login } => v_flex()
                .size_full()
                .child(div().flex_1().min_h_0().child(screen.clone()))
                .child(self.render_account(login, cx))
                .into_any_element(),
        }
    }
}

impl Render for Entrance {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.render_step(cx))
    }
}
