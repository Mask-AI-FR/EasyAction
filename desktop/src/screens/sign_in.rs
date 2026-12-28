//! La connexion : un bouton, puis le navigateur.

use std::sync::Arc;

use gpui_kit::{
    AppContext, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, IntoElement,
    ParentElement, Render, Styled, Task, Window,
    component::{
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    prelude::FluentBuilder,
    px,
};

use crate::{
    screens::{
        elements::{Page, failure_text},
        look::icon,
    },
    server_api::ServerApi,
    server_types::DesktopSessionRequest,
    sign_in::{SignInAttempt, SignInFailure},
};

/// La personne est connectée : l'API porte sa session.
pub struct SignedIn;

enum State {
    Idle {
        /// Pourquoi il faut se connecter, ou se reconnecter.
        reason: Option<String>,
    },
    Waiting {
        page: String,
        is_copied: bool,
        /// La détruire arrête l'attente et libère le port.
        attempt: Task<()>,
    },
}

pub struct SignInScreen {
    api: Arc<ServerApi>,
    state: State,
    focus_handle: FocusHandle,
}

impl EventEmitter<SignedIn> for SignInScreen {}

impl Focusable for SignInScreen {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SignInScreen {
    pub fn new(api: Arc<ServerApi>, reason: Option<SignInFailure>, cx: &mut Context<Self>) -> Self {
        Self {
            api,
            state: State::Idle {
                reason: reason.map(|reason| reason.message()),
            },
            focus_handle: cx.focus_handle(),
        }
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let attempt = match SignInAttempt::begin() {
            Ok(attempt) => attempt,
            Err(_) => return self.stop(Some(SignInFailure::NoPort), cx),
        };
        let page = attempt.page(self.api.address());
        cx.open_url(&page);
        let executor = cx.background_executor().clone();
        let waiting = cx.background_spawn(attempt.wait(executor));
        let attempt = cx.spawn_in(window, async move |this, cx| {
            let answer = waiting.await;
            // Une erreur de mise à jour, ici et plus bas : la fenêtre s'est fermée entre-temps.
            let _ = this.update_in(cx, |this, window, cx| {
                // La personne regarde son navigateur : on la rappelle, si le système le permet.
                window.activate_window();
                match answer {
                    Ok(request) => this.claim(request, window, cx),
                    Err(failure) => this.stop(Some(failure), cx),
                }
            });
        });
        self.state = State::Waiting {
            page,
            is_copied: false,
            attempt,
        };
        cx.notify();
    }

    /// Le navigateur a rendu un code : le serveur le change en session.
    fn claim(
        &mut self,
        request: DesktopSessionRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let claiming = self.api.ask(cx, move |api| api.claim(&request));
        let task = cx.spawn_in(window, async move |this, cx| {
            let answer = claiming.await;
            let _ = this.update(cx, |this, cx| match answer {
                Ok(()) => cx.emit(SignedIn),
                Err(failure) => this.stop(Some(SignInFailure::Server(failure)), cx),
            });
        });
        if let State::Waiting { attempt, .. } = &mut self.state {
            *attempt = task;
        }
    }

    fn stop(&mut self, reason: Option<SignInFailure>, cx: &mut Context<Self>) {
        self.state = State::Idle {
            reason: reason.map(|reason| reason.message()),
        };
        cx.notify();
    }

    fn render_idle(&self, reason: Option<String>, cx: &mut Context<Self>) -> Page {
        let button = Button::new("sign-in")
            .primary()
            .h(px(36.))
            .icon(icon("github"))
            .label("Sign in with GitHub")
            .track_focus(&self.focus_handle)
            .on_click(cx.listener(|this, _, window, cx| this.start(window, cx)));
        Page::new("Sign in to EasyActions")
            .text(
                "Run and follow the GitHub Actions pipelines of your organizations, in one place.",
            )
            .child(
                v_flex()
                    .gap_3()
                    .items_start()
                    .when_some(reason, |this, reason| this.child(failure_text(reason, cx)))
                    .child(button),
            )
    }

    fn copy_page(&mut self, cx: &mut Context<Self>) {
        if let State::Waiting {
            page, is_copied, ..
        } = &mut self.state
        {
            cx.write_to_clipboard(ClipboardItem::new_string(page.clone()));
            *is_copied = true;
            cx.notify();
        }
    }

    fn render_waiting(&self, is_copied: bool, cx: &mut Context<Self>) -> Page {
        let cancel = Button::new("cancel-sign-in")
            .outline()
            .label("Cancel")
            .on_click(cx.listener(|this, _, _, cx| this.stop(None, cx)));
        let label = if is_copied {
            "Address copied"
        } else {
            "Copy the address"
        };
        let copy = Button::new("copy-address")
            .ghost()
            .label(label)
            .on_click(cx.listener(|this, _, _, cx| this.copy_page(cx)));
        Page::new("Waiting for your browser")
            .text(
                "Finish the sign-in there. If no page opened, copy the address and open it in your \
                 browser.",
            )
            .waiting(true)
            .child(h_flex().gap_2().child(cancel).child(copy))
    }
}

impl Render for SignInScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.state {
            State::Idle { reason } => self.render_idle(reason.clone(), cx),
            State::Waiting { is_copied, .. } => self.render_waiting(*is_copied, cx),
        }
    }
}
