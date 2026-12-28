//! La déconnexion, qui se demande depuis deux écrans.

use std::sync::Arc;

use gpui_kit::{Context, EventEmitter, Task};

use crate::server_api::ServerApi;

/// La session est fermée, côté serveur.
pub struct SignedOut;

enum State {
    Idle,
    Sending(#[expect(dead_code, reason = "la détruire abandonnerait l'envoi")] Task<()>),
    Failed,
}

/// ÉCHEC FERMÉ : tant que le serveur n'a pas fermé la session, on reste connecté et on le dit.
pub struct SignOut {
    api: Arc<ServerApi>,
    state: State,
}

impl EventEmitter<SignedOut> for SignOut {}

impl SignOut {
    pub fn new(api: Arc<ServerApi>) -> Self {
        Self {
            api,
            state: State::Idle,
        }
    }

    pub fn is_sending(&self) -> bool {
        matches!(self.state, State::Sending(_))
    }

    pub fn failure(&self) -> Option<&'static str> {
        matches!(self.state, State::Failed).then_some("Sign-out failed. Please try again.")
    }

    pub fn start(&mut self, cx: &mut Context<Self>) {
        if self.is_sending() {
            return;
        }
        let asking = self.api.ask(cx, |api| api.sign_out());
        self.state = State::Sending(cx.spawn(async move |this, cx| {
            let answer = asking.await;
            // Une erreur ici : la fenêtre s'est fermée entre-temps.
            let _ = this.update(cx, |this, cx| this.finish(answer.is_ok(), cx));
        }));
        cx.notify();
    }

    /// Quelqu'un va se connecter, peut-être un autre : ni l'échec ni une réponse en retard ne le regardent.
    pub fn forget(&mut self) {
        self.state = State::Idle;
    }

    fn finish(&mut self, is_done: bool, cx: &mut Context<Self>) {
        if is_done {
            self.state = State::Idle;
            cx.emit(SignedOut);
        } else {
            self.state = State::Failed;
        }
        cx.notify();
    }
}
