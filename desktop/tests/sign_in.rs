//! La connexion dans le navigateur : ce que l'application ouvre, ce qu'elle accepte en retour, et tout ce
//! qu'elle refuse. Le « navigateur » de ces tests est un vrai client, sur cet ordinateur.

use std::{
    cell::RefCell,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    rc::Rc,
    thread::{self, JoinHandle},
    time::Duration,
};

use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine as _};
use easyactions_desktop::{
    config::ServerAddress,
    server_api::{ApiFailure, Refusal},
    server_types::{ApiErrorCode, DesktopSessionRequest, LoginErrorCode},
    sign_in::{SignInAttempt, SignInFailure},
};
use gpui_kit::{Task, TestAppContext};
use sha2::{Digest, Sha256};

type Outcome = Result<DesktopSessionRequest, SignInFailure>;

const CODE: &str = "a-code-that-works-once";

/// Une tentative en cours, vue du navigateur.
struct Attempt {
    page: String,
    port: u16,
    challenge: String,
    waiting: Task<Outcome>,
}

fn begin(cx: &TestAppContext) -> Attempt {
    let attempt = SignInAttempt::begin().expect("a free port");
    let server = ServerAddress::parse("https://easyactions.example.com").unwrap();
    let page = attempt.page(&server);
    let (_, question) = page.split_once('?').expect("a question");
    let (port, challenge) = question.split_once('&').expect("two values");
    let port = port
        .strip_prefix("port=")
        .and_then(|text| text.parse().ok())
        .expect("a port");
    let challenge = challenge
        .strip_prefix("challenge=")
        .expect("a challenge")
        .to_owned();
    let executor = cx.executor();
    let waiting = executor.spawn(attempt.wait(executor.clone()));
    Attempt {
        page,
        port,
        challenge,
        waiting,
    }
}

impl Attempt {
    fn answer(&self, rest: &str) -> String {
        get(&format!("/signed-in?challenge={}&{rest}", self.challenge))
    }
}

fn get(path: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/html\r\n\r\n")
}

/// Laisse passer un instant : l'horloge de l'application est celle du test, le navigateur est réel.
fn let_time_pass(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_millis(50));
    cx.run_until_parked();
    thread::sleep(Duration::from_millis(1));
}

fn send(port: u16, request: String) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("the app listens");
        stream
            .write_all(request.as_bytes())
            .expect("the request leaves");
        let mut reply = Vec::new();
        // Coupée sans réponse : ce qui est déjà arrivé suffit.
        let _ = stream.read_to_end(&mut reply);
        String::from_utf8(reply).expect("text")
    })
}

fn reply_to(request: String, port: u16, cx: &mut TestAppContext) -> String {
    let browser = send(port, request);
    for _ in 0..2_000 {
        if browser.is_finished() {
            return browser.join().expect("the browser's thread");
        }
        let_time_pass(cx);
    }
    panic!("the app never replied");
}

fn outcome_of(waiting: Task<Outcome>, cx: &mut TestAppContext) -> Outcome {
    let slot = Rc::new(RefCell::new(None));
    let filled = slot.clone();
    cx.update(|cx| {
        cx.spawn(async move |_| *filled.borrow_mut() = Some(waiting.await))
            .detach()
    });
    for _ in 0..2_000 {
        if let Some(outcome) = slot.borrow_mut().take() {
            return outcome;
        }
        let_time_pass(cx);
    }
    panic!("the wait never ended");
}

#[gpui_kit::test]
fn la_page_ouverte_porte_le_defi_et_jamais_son_secret(cx: &mut TestAppContext) {
    let attempt = begin(cx);
    let expected = format!(
        "https://easyactions.example.com/auth/desktop/start?port={}&challenge={}",
        attempt.port, attempt.challenge
    );
    assert_eq!(attempt.page, expected);
    let page = attempt.page.clone();
    let challenge = attempt.challenge.clone();
    reply_to(attempt.answer(&format!("code={CODE}")), attempt.port, cx);
    let claimed = outcome_of(attempt.waiting, cx).unwrap();
    // Même calcul que `codeChallengeOf` (`server/auth/pkce.ts`).
    assert_eq!(
        BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&claimed.verifier)),
        challenge
    );
    assert_eq!(claimed.verifier.len(), 43);
    assert!(!page.contains(&claimed.verifier));
}

#[gpui_kit::test]
fn deux_tentatives_n_ont_ni_le_meme_secret_ni_le_meme_defi(cx: &mut TestAppContext) {
    assert_ne!(begin(cx).challenge, begin(cx).challenge);
}

#[gpui_kit::test]
fn la_bonne_reponse_donne_le_code_et_une_page_qui_dit_de_revenir(cx: &mut TestAppContext) {
    let attempt = begin(cx);
    let reply = reply_to(attempt.answer(&format!("code={CODE}")), attempt.port, cx);
    assert!(reply.starts_with("HTTP/1.1 200 "), "{reply}");
    assert!(reply.contains("\r\nCache-Control: no-store\r\n"));
    assert!(reply.contains("\r\nContent-Security-Policy: default-src 'none'; "));
    assert!(!reply.contains("script"));
    assert!(reply.contains("Go back to EasyActions"));
    assert!(!reply.contains(CODE));
    assert_eq!(outcome_of(attempt.waiting, cx).unwrap().code, CODE);
}

#[gpui_kit::test]
fn toute_autre_visite_est_refusee_et_l_attente_continue(cx: &mut TestAppContext) {
    let attempt = begin(cx);
    let challenge = &attempt.challenge;
    let strangers = [
        get(&format!(
            "/signed-in?challenge={}&code=stolen",
            "x".repeat(43)
        )),
        get("/signed-in?code=stolen"),
        get("/signed-in"),
        get(&format!("/elsewhere?challenge={challenge}&code=stolen")),
        get(&format!("/signed-in?challenge={challenge}")),
        get(&format!("/signed-in?challenge={challenge}&code=")),
        attempt.answer("code=stolen").replacen("GET", "POST", 1) + "a body",
        "not a request\r\n\r\n".to_owned(),
    ];
    for request in strangers {
        let reply = reply_to(request.clone(), attempt.port, cx);
        assert!(
            reply.starts_with("HTTP/1.1 404 "),
            "{request:?} got {reply:?}"
        );
    }
    let endless = "a".repeat(64 * 1024);
    assert_eq!(reply_to(endless, attempt.port, cx), "");
    reply_to(attempt.answer(&format!("code={CODE}")), attempt.port, cx);
    assert_eq!(outcome_of(attempt.waiting, cx).unwrap().code, CODE);
}

#[gpui_kit::test]
fn un_refus_revient_avec_sa_raison(cx: &mut TestAppContext) {
    let reasons = [
        ("denied", LoginErrorCode::Denied),
        ("newer_reason", LoginErrorCode::Unrecognized),
    ];
    for (written, reason) in reasons {
        let attempt = begin(cx);
        let reply = reply_to(
            attempt.answer(&format!("error={written}")),
            attempt.port,
            cx,
        );
        assert!(reply.contains("The sign-in did not finish"), "{reply}");
        assert_eq!(
            outcome_of(attempt.waiting, cx),
            Err(SignInFailure::Refused(reason))
        );
    }
}

#[gpui_kit::test]
fn une_connexion_muette_ne_bloque_pas_la_vraie(cx: &mut TestAppContext) {
    let attempt = begin(cx);
    // Chromium en ouvre une d'avance, sans rien y écrire.
    let silent = TcpStream::connect((Ipv4Addr::LOCALHOST, attempt.port)).unwrap();
    let_time_pass(cx);
    reply_to(attempt.answer(&format!("code={CODE}")), attempt.port, cx);
    assert_eq!(outcome_of(attempt.waiting, cx).unwrap().code, CODE);
    drop(silent);
}

#[gpui_kit::test]
fn une_reponse_qui_arrive_en_morceaux_est_attendue(cx: &mut TestAppContext) {
    let attempt = begin(cx);
    let request = attempt.answer(&format!("code={CODE}"));
    let (start, end) = request.split_at(30);
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, attempt.port)).unwrap();
    stream.write_all(start.as_bytes()).unwrap();
    let_time_pass(cx);
    let_time_pass(cx);
    stream.write_all(end.as_bytes()).unwrap();
    assert_eq!(outcome_of(attempt.waiting, cx).unwrap().code, CODE);
}

#[gpui_kit::test]
fn apres_dix_minutes_l_attente_s_arrete(cx: &mut TestAppContext) {
    let attempt = begin(cx);
    cx.executor().advance_clock(Duration::from_secs(9 * 60));
    let_time_pass(cx);
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, attempt.port)).is_ok());
    cx.executor().advance_clock(Duration::from_secs(61));
    assert_eq!(outcome_of(attempt.waiting, cx), Err(SignInFailure::TooLate));
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, attempt.port)).is_err());
}

#[gpui_kit::test]
fn abandonner_libere_le_port(cx: &mut TestAppContext) {
    let attempt = begin(cx);
    let_time_pass(cx);
    assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, attempt.port)).is_err());
    drop(attempt.waiting);
    let_time_pass(cx);
    TcpListener::bind((Ipv4Addr::LOCALHOST, attempt.port)).expect("the port is free again");
}

#[gpui_kit::test]
fn l_attente_n_est_joignable_que_par_la_boucle_locale(cx: &mut TestAppContext) {
    let attempt = begin(cx);
    // Une écoute sur toutes les adresses répondrait aussi sur celle-ci.
    let another = SocketAddr::from((Ipv4Addr::new(127, 0, 0, 2), attempt.port));
    assert!(TcpStream::connect(another).is_err());
}

#[test]
fn chaque_echec_de_connexion_se_lit() {
    let too_long = "The sign-in took too long or was interrupted. Please try again.";
    let refused = |status, code| {
        SignInFailure::Server(ApiFailure::Refused(Refusal {
            status,
            code,
            retry_after_seconds: None,
            sso_url: None,
        }))
    };
    let expected = [
        (SignInFailure::TooLate, too_long),
        (SignInFailure::Refused(LoginErrorCode::Expired), too_long),
        // Le serveur a perdu ou déjà donné cette connexion : pour la personne, c'est la même chose.
        (refused(401, ApiErrorCode::Unauthorized), too_long),
        (
            SignInFailure::Refused(LoginErrorCode::Denied),
            "You cancelled the authorization on GitHub.",
        ),
        (
            SignInFailure::Server(ApiFailure::Unreachable),
            "EasyActions is unreachable. Check your connection, then try again.",
        ),
    ];
    for (failure, text) in expected {
        assert_eq!(failure.message(), text);
    }
}
