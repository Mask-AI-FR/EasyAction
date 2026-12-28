//! La connexion par le navigateur (RFC 8252, retour sur la boucle locale), puis la session confiée au
//! stockage de secrets du système. Protocole : `domain/desktopContract.ts`.

use std::{
    io::{self, ErrorKind, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    time::Duration,
};

use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine as _};
use gpui_kit::{App, BackgroundExecutor, Result, Task};
use serde::{
    Deserialize,
    de::{IntoDeserializer, value},
};
use sha2::{Digest, Sha256};

use crate::{
    config::ServerAddress,
    server_api::{ApiFailure, Gate},
    server_types::{DESKTOP_RETURN_PATH, DesktopSessionRequest, LoginErrorCode},
};

/// Durée d'une autorisation de GitHub, et du cookie que le serveur pose dans le navigateur.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
/// Écart entre deux coups d'œil au port : invisible pour la personne, presque gratuit pour la machine.
const PAUSE: Duration = Duration::from_millis(50);
/// Le retour d'un navigateur tient dans bien moins ; au-delà, ce n'est pas lui.
const LONGEST_REQUEST: usize = 16 * 1024;
const REPLY_PATIENCE: Duration = Duration::from_secs(1);
const RETURN_PAGE: &str = include_str!("../assets/signed-in.html");

type Outcome = Result<DesktopSessionRequest, SignInFailure>;

/// Une connexion demandée au navigateur. L'application écoute sur un port de cet ordinateur ; son secret
/// ne la quitte qu'au moment de réclamer la session. La détruire arrête l'attente et libère le port.
pub struct SignInAttempt {
    listener: TcpListener,
    port: u16,
    verifier: String,
    challenge: String,
}

impl SignInAttempt {
    pub fn begin() -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let mut secret = [0; 32];
        getrandom::fill(&mut secret)?;
        let verifier = BASE64_URL_SAFE_NO_PAD.encode(secret);
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        Ok(Self {
            listener,
            port,
            verifier,
            challenge,
        })
    }

    /// L'adresse à ouvrir dans le navigateur.
    pub fn page(&self, server: &ServerAddress) -> String {
        let Self {
            port, challenge, ..
        } = self;
        server.page(&format!(
            "/auth/desktop/start?port={port}&challenge={challenge}"
        ))
    }

    pub async fn wait(self, executor: BackgroundExecutor) -> Outcome {
        let deadline = executor.now() + PATIENCE;
        let mut visitors = Vec::new();
        while executor.now() < deadline {
            self.welcome(&mut visitors);
            if let Some(outcome) = self.hear(&mut visitors) {
                return outcome;
            }
            executor.timer(PAUSE).await;
        }
        Err(SignInFailure::TooLate)
    }

    fn welcome(&self, visitors: &mut Vec<Visitor>) {
        // Une erreur veut dire « plus personne pour l'instant », ou un visiteur déjà reparti : on
        // repasse dans un instant, jusqu'à la fin de l'attente.
        while let Ok((stream, _)) = self.listener.accept() {
            if stream.set_nonblocking(true).is_ok() {
                visitors.push(Visitor {
                    stream,
                    received: Vec::new(),
                });
            }
        }
    }

    /// Répond à chaque visiteur qui a fini de parler. Les autres restent : un navigateur ouvre parfois
    /// une connexion d'avance, sans rien y écrire.
    fn hear(&self, visitors: &mut Vec<Visitor>) -> Option<Outcome> {
        let mut answer = None;
        visitors.retain_mut(|visitor| match visitor.listen() {
            Heard::NotYet => true,
            Heard::Gone => false,
            Heard::Request(line) => {
                let outcome = self.outcome_in(&line);
                visitor.reply(outcome.as_ref());
                answer = answer.take().or(outcome);
                false
            }
        });
        answer
    }

    /// ÉCHEC FERMÉ : tout ce qui n'est pas la réponse attendue est ignoré. Une page web ne connaît pas le
    /// défi : en parlant à ce port, elle ne peut ni terminer cette connexion avec le compte de quelqu'un
    /// d'autre, ni l'annuler. Ce que ce défi n'empêche pas est écrit dans `docs/SECURITY.md`, §3.
    fn outcome_in(&self, request_line: &str) -> Option<Outcome> {
        let address = request_line.strip_prefix("GET ")?.split(' ').next()?;
        let (path, question) = address.split_once('?')?;
        let value_of = |name: &str| {
            question
                .split('&')
                .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
        };
        if path != DESKTOP_RETURN_PATH || value_of("challenge")? != self.challenge {
            return None;
        }
        if let Some(reason) = value_of("error") {
            return Some(Err(SignInFailure::Refused(login_error(reason))));
        }
        let code = value_of("code").filter(|code| !code.is_empty())?.to_owned();
        Some(Ok(DesktopSessionRequest {
            code,
            verifier: self.verifier.clone(),
        }))
    }
}

fn login_error(written: &str) -> LoginErrorCode {
    let deserializer: value::StrDeserializer<'_, value::Error> = written.into_deserializer();
    LoginErrorCode::deserialize(deserializer).unwrap_or(LoginErrorCode::Unrecognized)
}

struct Visitor {
    stream: TcpStream,
    received: Vec<u8>,
}

enum Heard {
    NotYet,
    Gone,
    /// La première ligne d'une demande arrivée en entier.
    Request(String),
}

impl Visitor {
    fn listen(&mut self) -> Heard {
        let mut piece = [0; 2048];
        loop {
            match self.stream.read(&mut piece) {
                Ok(0) => return Heard::Gone,
                Ok(length) => self.received.extend_from_slice(&piece[..length]),
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Heard::NotYet,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Heard::Gone,
            }
            if self.received.windows(4).any(|end| end == b"\r\n\r\n") {
                let text = String::from_utf8_lossy(&self.received);
                return Heard::Request(text.lines().next().unwrap_or_default().to_owned());
            }
            if self.received.len() > LONGEST_REQUEST {
                return Heard::Gone;
            }
        }
    }

    fn reply(&mut self, outcome: Option<&Outcome>) {
        let (status, heading, text) = match outcome {
            Some(Ok(_)) => (
                "200 OK",
                "Signed in with GitHub",
                "Go back to EasyActions. You can close this tab.",
            ),
            Some(Err(_)) => (
                "200 OK",
                "The sign-in did not finish",
                "Go back to EasyActions to see why. You can close this tab.",
            ),
            None => (
                "404 Not Found",
                "Nothing here",
                "This address belongs to EasyActions.",
            ),
        };
        let page = RETURN_PAGE
            .replace("{{heading}}", heading)
            .replace("{{text}}", text);
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; \
             style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'; \
             frame-ancestors 'none'\r\nReferrer-Policy: no-referrer\r\n\
             X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let sending = self
            .stream
            .set_nonblocking(false)
            .and_then(|()| self.stream.set_write_timeout(Some(REPLY_PATIENCE)))
            .and_then(|()| self.stream.write_all(reply.as_bytes()));
        // ÉCHEC OUVERT : la réponse de GitHub est déjà comprise. Une page que le navigateur n'a pas pu
        // recevoir n'y change rien, et l'application dit elle-même où elle en est.
        drop(sending);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInFailure {
    /// Rien n'est revenu du navigateur à temps.
    TooLate,
    /// GitHub, ou la personne sur GitHub, a dit non.
    Refused(LoginErrorCode),
    /// Aucun port où attendre le navigateur.
    NoPort,
    Server(ApiFailure),
}

impl SignInFailure {
    /// Mêmes textes que le site (`ERROR_MESSAGES`, `app/pages/login.ts`).
    pub fn message(&self) -> String {
        let reason = match self {
            Self::TooLate => LoginErrorCode::Expired,
            Self::Refused(reason) => *reason,
            // Le serveur ne connaît plus cette connexion : trop tard, ou déjà réclamée.
            Self::Server(failure) if failure.gate() == Some(Gate::SignIn) => {
                LoginErrorCode::Expired
            }
            Self::Server(failure) => return format!("{}. {}", failure.heading(), failure.advice()),
            Self::NoPort => {
                return "This computer has no free port for your browser to answer on. Close some \
                        programs, then try again."
                    .to_owned();
            }
        };
        let text = match reason {
            LoginErrorCode::Expired => {
                "The sign-in took too long or was interrupted. Please try again."
            }
            LoginErrorCode::Denied => "You cancelled the authorization on GitHub.",
            LoginErrorCode::Github => {
                "GitHub did not complete the sign-in. Please try again in a moment."
            }
            LoginErrorCode::Config => {
                "The GitHub App must have “Expire user authorization tokens” enabled. Ask the \
                 maintainer to fix its settings."
            }
            LoginErrorCode::Unavailable => {
                "EasyActions could not check your session. Please try again."
            }
            LoginErrorCode::Ended => "Your session has ended. Please sign in again.",
            LoginErrorCode::Unrecognized => "The sign-in did not finish. Please try again.",
        };
        text.to_owned()
    }
}

/// Où garder la session (le cookie entier) d'un lancement à l'autre. Un trait, parce que la plateforme
/// de test de gpui ne retient rien.
pub trait SecretStore {
    fn read(&self, server: &ServerAddress, cx: &App) -> Task<Result<Option<String>>>;
    fn write(&self, server: &ServerAddress, cookie: &str, cx: &App) -> Task<Result<()>>;
    fn delete(&self, server: &ServerAddress, cx: &App) -> Task<Result<()>>;
}

/// Le Secret Service (GNOME Keyring, KWallet…), à travers gpui.
pub struct SystemSecrets;

impl SystemSecrets {
    /// Un serveur, une session : changer d'adresse ne perd pas l'autre.
    fn key(server: &ServerAddress) -> String {
        format!("easyactions:{}", server.origin())
    }
}

impl SecretStore for SystemSecrets {
    fn read(&self, server: &ServerAddress, cx: &App) -> Task<Result<Option<String>>> {
        let reading = cx.read_credentials(&Self::key(server));
        cx.background_executor().spawn(async move {
            let found = reading.await?;
            // Autre chose que du texte n'est pas notre cookie : la connexion sera redemandée.
            Ok(found.and_then(|(_, secret)| String::from_utf8(secret).ok()))
        })
    }

    fn write(&self, server: &ServerAddress, cookie: &str, cx: &App) -> Task<Result<()>> {
        cx.write_credentials(&Self::key(server), "session", cookie.as_bytes())
    }

    fn delete(&self, server: &ServerAddress, cx: &App) -> Task<Result<()>> {
        cx.delete_credentials(&Self::key(server))
    }
}
