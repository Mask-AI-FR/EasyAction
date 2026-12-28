//! Le seul fichier qui appelle le serveur. Rien ici ne parle à GitHub : ses jetons restent côté serveur.
//!
//! Les appels sont bloquants : ils partent du pool de threads de gpui, jamais du fil de l'écran.

use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui_kit::{App, Task};
use serde::{Serialize, de::DeserializeOwned};
use ureq::{
    Agent, Body, RequestBuilder,
    http::{
        HeaderMap, Response, StatusCode,
        header::{ACCEPT, COOKIE, ORIGIN, SET_COOKIE},
    },
    tls::{RootCerts, TlsConfig},
};

use crate::{
    config::ServerAddress,
    server_types::{
        ApiErrorBody, ApiErrorCode, BranchesBody, DesktopSessionRequest, DispatchBody,
        DispatchRequestBody, OrgsBody, ReposBody, RunsBody, SessionBody, VerifyRequest,
        WorkflowsBody,
    },
};

const PATIENCE: Duration = Duration::from_secs(30);
/// Lancer beaucoup de pipelines est long. Plus que le serveur lui-même (`HTTP_IDLE_TIMEOUT_SECONDS`,
/// 255 s au plus) : c'est sa réponse qu'on veut, pas un abandon qui laisserait un doute.
const START_PATIENCE: Duration = Duration::from_secs(260);
const USER_AGENT: &str = concat!("easyactions-desktop/", env!("CARGO_PKG_VERSION"));
/// Nom du cookie de session (`server/auth/sessionCookie.ts`), que précède `__Host-` en https.
const SESSION_COOKIE: &str = "pipliner_session";

pub struct ServerApi {
    address: ServerAddress,
    reads: Agent,
    sends: Agent,
    cookie: Mutex<Option<String>>,
    is_answering: AtomicBool,
}

impl ServerApi {
    pub fn new(address: ServerAddress) -> Self {
        Self {
            reads: agent(&address, 4),
            // Jamais une connexion gardée : morte sans qu'on le sache, elle ferait échouer l'envoi avant
            // son départ, et l'écran dirait à tort que des pipelines ont peut-être démarré.
            sends: agent(&address, 0),
            address,
            cookie: Mutex::new(None),
            is_answering: AtomicBool::new(true),
        }
    }

    pub fn address(&self) -> &ServerAddress {
        &self.address
    }

    /// Le dernier appel a-t-il eu une réponse, même un refus ?
    pub fn is_answering(&self) -> bool {
        self.is_answering.load(Ordering::Relaxed)
    }

    /// Le cookie de session entier (`nom=valeur`), à garder dans le stockage de secrets du système.
    pub fn cookie(&self) -> Option<String> {
        self.held_cookie().clone()
    }

    pub fn use_cookie(&self, cookie: Option<String>) {
        *self.held_cookie() = cookie.as_deref().and_then(session_cookie_in);
    }

    /// Fait un appel hors du fil de l'écran. Détruire la tâche oublie sa réponse.
    pub fn ask<T: Send + 'static>(
        self: &Arc<Self>,
        cx: &App,
        call: impl FnOnce(&Self) -> Result<T, ApiFailure> + Send + 'static,
    ) -> Task<Result<T, ApiFailure>> {
        let api = self.clone();
        cx.background_executor().spawn(async move { call(&api) })
    }

    pub fn session(&self) -> Result<SessionBody, ApiFailure> {
        self.read("/api/session")
    }

    pub fn orgs(&self) -> Result<OrgsBody, ApiFailure> {
        self.read("/api/orgs")
    }

    pub fn repos(&self, org: &str) -> Result<ReposBody, ApiFailure> {
        self.read(&format!("/api/orgs/{}/repos", encoded(org)))
    }

    pub fn branches(&self, owner: &str, repo: &str) -> Result<BranchesBody, ApiFailure> {
        self.read(&format!("{}/branches", repo_path(owner, repo)))
    }

    pub fn workflows(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
    ) -> Result<WorkflowsBody, ApiFailure> {
        let question = format!("branch={}", encoded(branch));
        self.read(&format!("{}/workflows?{question}", repo_path(owner, repo)))
    }

    /// `since` : l'instant à partir duquel GitHub cherche ces exécutions (ISO 8601, UTC).
    pub fn runs(
        &self,
        owner: &str,
        repo: &str,
        ids: &[u64],
        since: &str,
    ) -> Result<RunsBody, ApiFailure> {
        let ids: Vec<_> = ids.iter().map(u64::to_string).collect();
        let question = format!("ids={}&since={}", encoded(&ids.join(",")), encoded(since));
        self.read(&format!("{}/runs?{question}", repo_path(owner, repo)))
    }

    /// Lance des pipelines, pour de vrai. Un échec n'est jamais suivi d'un second envoi :
    /// `is_certain_refusal` dit si l'on peut affirmer que rien n'a démarré.
    pub fn dispatch(&self, request: &DispatchRequestBody) -> Result<DispatchBody, ApiFailure> {
        understood(&self.send("/api/dispatches", request, START_PATIENCE)?)
    }

    pub fn verify(&self, request: &VerifyRequest) -> Result<(), ApiFailure> {
        self.send("/api/account/two-factor/verify", request, PATIENCE)
            .map(drop)
    }

    /// ÉCHEC FERMÉ : une réponse favorable sans cookie de session n'ouvre rien.
    pub fn claim(&self, request: &DesktopSessionRequest) -> Result<(), ApiFailure> {
        self.use_cookie(None);
        self.send("/auth/desktop/session", request, PATIENCE)?;
        self.held_cookie()
            .as_ref()
            .map(drop)
            .ok_or(ApiFailure::NotEasyActions)
    }

    /// ÉCHEC FERMÉ : tant que le serveur n'a pas fermé la session, on reste connecté et on le dit.
    pub fn sign_out(&self) -> Result<(), ApiFailure> {
        self.send("/auth/logout", &(), PATIENCE)?;
        self.use_cookie(None);
        Ok(())
    }

    fn read<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiFailure> {
        let request = self.with_session(self.reads.get(self.address.page(path)));
        understood(&self.accepted(request.call())?)
    }

    fn send(
        &self,
        path: &str,
        body: &impl Serialize,
        patience: Duration,
    ) -> Result<String, ApiFailure> {
        let request = self.with_session(self.sends.post(self.address.page(path)));
        let request = request.config().timeout_global(Some(patience)).build();
        // Le serveur refuse tout envoi qui ne vient pas de sa propre adresse (`originGuard.ts`).
        self.accepted(
            request
                .header(ORIGIN, self.address.origin())
                .send_json(body),
        )
    }

    fn with_session<B>(&self, request: RequestBuilder<B>) -> RequestBuilder<B> {
        let request = request.header(ACCEPT, "application/json");
        match self.cookie() {
            Some(cookie) => request.header(COOKIE, cookie),
            None => request,
        }
    }

    fn accepted(&self, sent: Result<Response<Body>, ureq::Error>) -> Result<String, ApiFailure> {
        let answer = self.answer_in(sent);
        let is_answering = !matches!(answer, Err(ApiFailure::Unreachable));
        self.is_answering.store(is_answering, Ordering::Relaxed);
        answer
    }

    fn answer_in(&self, sent: Result<Response<Body>, ureq::Error>) -> Result<String, ApiFailure> {
        // Réseau, certificat ou délai : dans tous les cas, EasyActions n'a pas répondu. Le navigateur,
        // que l'écran propose d'ouvrir à cette adresse, montre la cause exacte.
        let mut response = sent.map_err(|_| ApiFailure::Unreachable)?;
        let text = response
            .body_mut()
            .read_to_string()
            .map_err(|_| ApiFailure::Unreachable)?;
        if !response.status().is_success() {
            return Err(failure_of(response.status(), &text));
        }
        self.keep_new_cookie(response.headers());
        Ok(text)
    }

    /// La connexion et le code du jour ouvrent une session neuve : l'ancien cookie ne vaut plus rien.
    fn keep_new_cookie(&self, headers: &HeaderMap) {
        let written = headers
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok());
        if let Some(cookie) = written.filter_map(session_cookie_in).next_back() {
            *self.held_cookie() = Some(cookie);
        }
    }

    fn held_cookie(&self) -> MutexGuard<'_, Option<String>> {
        // Une simple valeur remplacée d'un coup : elle reste juste même si un autre fil a paniqué.
        self.cookie.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn agent(address: &ServerAddress, kept_connections: usize) -> Agent {
    // Les certificats de confiance du système, donc aussi celui d'une entreprise.
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .user_agent(USER_AGENT)
        .tls_config(tls)
        .proxy(address.proxy())
        .timeout_global(Some(PATIENCE))
        .max_idle_connections(kept_connections)
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into()
}

fn repo_path(owner: &str, repo: &str) -> String {
    format!("/api/repos/{}/{}", encoded(owner), encoded(repo))
}

/// Comme `encodeURIComponent` : une branche peut contenir `/`, `#`, `+` ou des accents.
fn encoded(text: &str) -> String {
    let written = text.bytes().map(|byte| match byte {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02X}"),
    });
    written.collect()
}

/// Le cookie de session d'un en-tête `Set-Cookie`, sans ses attributs. Un cookie effacé (vide), ou un
/// autre, n'en est pas un.
fn session_cookie_in(written: &str) -> Option<String> {
    let cookie = written.split(';').next()?.trim();
    let (name, value) = cookie.split_once('=')?;
    let is_ours = name.trim_start_matches("__Host-") == SESSION_COOKIE;
    let is_whole = !value.is_empty() && cookie.bytes().all(|byte| byte.is_ascii_graphic());
    (is_ours && is_whole).then(|| cookie.to_owned())
}

fn understood<T: DeserializeOwned>(text: &str) -> Result<T, ApiFailure> {
    serde_json::from_str(text).map_err(|_| ApiFailure::NotEasyActions)
}

fn failure_of(status: StatusCode, text: &str) -> ApiFailure {
    match serde_json::from_str::<ApiErrorBody>(text) {
        Ok(ApiErrorBody { detail }) => ApiFailure::Refused(Refusal {
            status: status.as_u16(),
            code: detail.code,
            retry_after_seconds: detail.retry_after_seconds,
            sso_url: detail.sso_url,
        }),
        // EasyActions met toujours sa forme d'erreur, même en panne : sans elle, c'est un relais (Caddy,
        // Nginx) qui parle devant un serveur arrêté.
        Err(_) if status.is_server_error() => ApiFailure::Unreachable,
        Err(_) => ApiFailure::NotEasyActions,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiFailure {
    /// Personne n'a répondu, ou pas jusqu'au bout.
    Unreachable,
    /// Quelque chose d'autre répond à cette adresse.
    NotEasyActions,
    Refused(Refusal),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    pub code: ApiErrorCode,
    pub retry_after_seconds: Option<u64>,
    /// Page de GitHub où ouvrir l'accès à l'organisation (`sso_required`).
    pub sso_url: Option<String>,
}

/// Ce que la personne doit refaire avant de continuer. Qui s'est fait refuser l'émet tel quel, jusqu'au cadre
/// qui ramène à l'entrée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    SignIn,
    DailyCode,
}

impl ApiFailure {
    pub fn gate(&self) -> Option<Gate> {
        match self {
            Self::Refused(Refusal { status: 401, .. }) => Some(Gate::SignIn),
            Self::Refused(Refusal {
                code: ApiErrorCode::SecondFactorRequired,
                ..
            }) => Some(Gate::DailyCode),
            _ => None,
        }
    }

    /// ÉCHEC FERMÉ : seul un refus d'EasyActions (4xx) prouve que rien n'a démarré. Tout le reste est un
    /// doute, et un doute se dit.
    pub fn is_certain_refusal(&self) -> bool {
        matches!(
            self,
            Self::Refused(Refusal {
                status: 400..=499,
                ..
            })
        )
    }

    pub fn heading(&self) -> &'static str {
        match self {
            Self::Unreachable => "EasyActions is unreachable",
            Self::NotEasyActions => "This address does not answer like EasyActions",
            Self::Refused(refusal) => refusal.heading(),
        }
    }

    pub fn advice(&self) -> String {
        match self {
            Self::Unreachable => "Check your connection, then try again.".to_owned(),
            Self::NotEasyActions => {
                "Check the address. If this network has its own sign-in page, open it first."
                    .to_owned()
            }
            Self::Refused(refusal) => refusal.advice(),
        }
    }
}

/// Mêmes textes que le site (`errorCopy`, `app/services/api-client.ts`).
impl Refusal {
    fn heading(&self) -> &'static str {
        match self.code {
            ApiErrorCode::SsoRequired => "Single sign-on required",
            ApiErrorCode::RateLimited => "GitHub rate limit reached",
            ApiErrorCode::NotFound => "Organization not available",
            ApiErrorCode::Forbidden => "Access refused by GitHub",
            ApiErrorCode::InvalidCode => "Wrong code",
            ApiErrorCode::CodeLocked => "Too many wrong codes",
            ApiErrorCode::SetupRequired => "EasyActions is not set up yet",
            ApiErrorCode::Upstream => "GitHub did not answer",
            _ => "EasyActions could not do this",
        }
    }

    fn advice(&self) -> String {
        let minutes = self.retry_after_seconds.unwrap_or(60).div_ceil(60).max(1);
        let text = match self.code {
            ApiErrorCode::RateLimited => {
                return format!("GitHub asks to wait about {minutes} min before the next request.");
            }
            ApiErrorCode::CodeLocked => return format!("Try again in about {minutes} min."),
            ApiErrorCode::SsoRequired => {
                "Authorize the GitHub App for this organization's single sign-on on GitHub, then try again."
            }
            ApiErrorCode::NotFound => {
                "The GitHub App is not installed on this organization, or you cannot see it."
            }
            ApiErrorCode::Forbidden => {
                "The organization may restrict GitHub Apps, or your role does not allow this."
            }
            ApiErrorCode::InvalidCode => {
                "Check that your phone shows the right time, then type the new code."
            }
            ApiErrorCode::SetupRequired => {
                "Its GitHub App connection must be entered on the setup page first."
            }
            _ => "Please try again in a moment.",
        };
        text.to_owned()
    }
}
