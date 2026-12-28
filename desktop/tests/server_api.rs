//! Les appels au serveur, contre un vrai serveur HTTP local : ce qui part, et comment chaque réponse
//! est comprise.

mod support;

use std::{env, process::Command};

use easyactions_desktop::{
    config::ServerAddress,
    server_api::{ApiFailure, Gate, Refusal, ServerApi},
    server_types::{
        ApiErrorCode, DesktopSessionRequest, DispatchRequestBody, DispatchTarget, RunStatus,
        SecondFactorState, VerifyRequest, VerifyRequestCode,
    },
};
use serde_json::{Value, json};
use support::fake_server::{Answer, FakeServer};

const COOKIE: &str = "pipliner_session=first";
const VERIFY: &str = "POST /api/account/two-factor/verify";
const CLAIM: &str = "POST /auth/desktop/session";

fn session() -> Value {
    json!({
        "user": { "login": "sam", "avatarUrl": "https://example.com/sam.png", "role": "member" },
        "secondFactor": "verified",
        "expiresAt": "2026-12-28T08:00:00.000Z",
        "limits": { "dispatchMaxTargets": 50, "runPollMinSeconds": 5, "runTrackMaxMinutes": 60 }
    })
}

fn run_in_state(status: &str) -> Value {
    json!({
        "id": 9, "workflowId": 7, "branch": "main", "event": "workflow_dispatch", "status": status,
        "conclusion": null, "htmlUrl": "https://github.com/acme/web/actions/runs/9",
        "createdAt": "2026-12-27T10:00:00Z", "startedAt": null, "updatedAt": "2026-12-27T10:00:00Z"
    })
}

fn code() -> VerifyRequest {
    VerifyRequest::Code(VerifyRequestCode {
        code: "123456".to_owned(),
    })
}

fn claim() -> DesktopSessionRequest {
    DesktopSessionRequest {
        code: "the-code".to_owned(),
        verifier: "the-verifier".to_owned(),
    }
}

fn one_start() -> DispatchRequestBody {
    let target = DispatchTarget {
        owner: "acme".to_owned(),
        repo: "web".to_owned(),
        workflow_id: 7,
        r#ref: "main".to_owned(),
    };
    DispatchRequestBody {
        targets: vec![target],
    }
}

fn signed_in(server: &FakeServer) -> ServerApi {
    let api = ServerApi::new(server.address());
    api.use_cookie(Some(COOKIE.to_owned()));
    api
}

#[test]
fn la_session_part_avec_son_cookie_et_se_lit() {
    let server = FakeServer::start();
    server.answer("GET /api/session", Answer::json(session()));
    let body = signed_in(&server).session().unwrap();
    assert_eq!(
        (body.user.login.as_str(), body.second_factor),
        ("sam", SecondFactorState::Verified)
    );
    assert_eq!(server.calls()[0].header("cookie"), Some(COOKIE));
}

#[test]
fn sans_session_aucun_cookie_ne_part() {
    let server = FakeServer::start();
    let _ = ServerApi::new(server.address()).session();
    assert_eq!(server.calls()[0].header("cookie"), None);
}

#[test]
fn le_code_du_jour_accepte_remplace_le_cookie() {
    let server = FakeServer::start();
    let renewed = "pipliner_session=second; Max-Age=2592000; Path=/; HttpOnly; SameSite=Lax";
    server.answer(VERIFY, Answer::done().with_header("Set-Cookie", renewed));
    server.answer("GET /api/session", Answer::json(session()));
    let api = signed_in(&server);
    api.verify(&code()).unwrap();
    api.session().unwrap();
    assert_eq!(api.cookie().as_deref(), Some("pipliner_session=second"));
    assert_eq!(
        server.calls_to("GET /api/session")[0].header("cookie"),
        api.cookie().as_deref()
    );
    assert_eq!(
        server.calls_to(VERIFY)[0].json(),
        json!({ "code": "123456" })
    );
}

#[test]
fn la_connexion_reclamee_donne_le_cookie_et_lui_seul() {
    let server = FakeServer::start();
    let answer = Answer::done()
        .with_header(
            "Set-Cookie",
            "__Host-pipliner_oauth=; Max-Age=0; Path=/; Secure",
        )
        .with_header(
            "Set-Cookie",
            "__Host-pipliner_session=mine; Path=/; HttpOnly; Secure",
        );
    server.answer(CLAIM, answer);
    let api = ServerApi::new(server.address());
    api.claim(&claim()).unwrap();
    assert_eq!(
        api.cookie().as_deref(),
        Some("__Host-pipliner_session=mine")
    );
    let sent = json!({ "code": "the-code", "verifier": "the-verifier" });
    assert_eq!(server.calls_to(CLAIM)[0].json(), sent);
}

#[test]
fn une_connexion_acceptee_sans_cookie_n_est_pas_une_connexion() {
    let server = FakeServer::start();
    let api = ServerApi::new(server.address());
    let erased = Answer::done().with_header("Set-Cookie", "pipliner_session=; Max-Age=0; Path=/");
    for answer in [Answer::done(), erased] {
        server.answer(CLAIM, answer);
        assert_eq!(api.claim(&claim()), Err(ApiFailure::NotEasyActions));
        assert_eq!(api.cookie(), None);
    }
}

#[test]
fn se_deconnecter_oublie_le_cookie_seulement_si_le_serveur_l_a_fait() {
    let mut server = FakeServer::start();
    server.answer("POST /auth/logout", Answer::done());
    let api = signed_in(&server);
    server.stop();
    assert_eq!(api.sign_out(), Err(ApiFailure::Unreachable));
    assert_eq!(api.cookie().as_deref(), Some(COOKIE));
    server.start_again();
    api.sign_out().unwrap();
    assert_eq!(api.cookie(), None);
}

#[test]
fn chaque_envoi_porte_l_origine_du_serveur_et_une_connexion_neuve() {
    let server = FakeServer::start();
    server.answer("GET /api/session", Answer::json(session()));
    server.answer(
        "POST /api/dispatches",
        Answer::json(json!({ "outcomes": [] })),
    );
    for route in [VERIFY, CLAIM, "POST /auth/logout"] {
        server.answer(
            route,
            Answer::done().with_header("Set-Cookie", "pipliner_session=next; Path=/"),
        );
    }
    let api = signed_in(&server);
    api.session().unwrap();
    api.session().unwrap();
    api.verify(&code()).unwrap();
    api.dispatch(&one_start()).unwrap();
    api.claim(&claim()).unwrap();
    api.sign_out().unwrap();
    let calls = server.calls();
    assert_eq!(
        calls[0].connection, calls[1].connection,
        "two reads share a connection"
    );
    for (index, call) in calls.iter().enumerate().skip(2) {
        assert_eq!(
            call.header("origin"),
            Some(server.address().origin()),
            "{}",
            call.route
        );
        // Une connexion gardée peut être déjà morte : l'envoi échouerait sans qu'on sache s'il est parti.
        let is_reused = calls[..index]
            .iter()
            .any(|before| before.connection == call.connection);
        assert!(!is_reused, "{} reused a connection", call.route);
    }
}

#[test]
fn un_nom_de_branche_arrive_entier() {
    let server = FakeServer::start();
    server.answer(
        "GET /api/repos/acme/web.site/workflows",
        Answer::json(json!({ "branch": "feature/été#1+a&b", "workflows": [] })),
    );
    signed_in(&server)
        .workflows("acme", "web.site", "feature/été#1+a&b")
        .unwrap();
    let expected =
        "GET /api/repos/acme/web.site/workflows?branch=feature%2F%C3%A9t%C3%A9%231%2Ba%26b";
    assert_eq!(server.calls()[0].route, expected);
}

#[test]
fn chaque_lecture_va_a_son_adresse() {
    let server = FakeServer::start();
    let api = signed_in(&server);
    let _ = (
        api.orgs(),
        api.repos("acme-cloud"),
        api.branches("acme", "web"),
    );
    let _ = api.runs("acme", "web", &[9, 10], "2026-12-27T10:00:00Z");
    let routes: Vec<_> = server.calls().into_iter().map(|call| call.route).collect();
    let expected = [
        "GET /api/orgs",
        "GET /api/orgs/acme-cloud/repos",
        "GET /api/repos/acme/web/branches",
        "GET /api/repos/acme/web/runs?ids=9%2C10&since=2026-12-27T10%3A00%3A00Z",
    ];
    assert_eq!(routes, expected);
}

#[test]
fn chaque_refus_mene_a_la_bonne_porte() {
    let server = FakeServer::start();
    let api = signed_in(&server);
    let gate_after = |status, code| {
        server.answer("GET /api/orgs", Answer::refused(status, code));
        api.orgs().unwrap_err().gate()
    };
    assert_eq!(gate_after(401, "unauthorized"), Some(Gate::SignIn));
    assert_eq!(
        gate_after(403, "second_factor_required"),
        Some(Gate::DailyCode)
    );
    assert_eq!(gate_after(403, "forbidden"), None);
    assert_eq!(gate_after(503, "setup_required"), None);
    assert_eq!(ApiFailure::Unreachable.gate(), None);
}

#[test]
fn un_refus_garde_son_delai_et_son_adresse() {
    let server = FakeServer::start();
    let detail = json!({
        "code": "sso_required", "message": "", "retryAfterSeconds": 90, "ssoUrl": "https://github.com/orgs/acme/sso"
    });
    server.answer("GET /api/orgs", Answer::refused_with(403, detail));
    let refusal = Refusal {
        status: 403,
        code: ApiErrorCode::SsoRequired,
        retry_after_seconds: Some(90),
        sso_url: Some("https://github.com/orgs/acme/sso".to_owned()),
    };
    assert_eq!(signed_in(&server).orgs(), Err(ApiFailure::Refused(refusal)));
}

#[test]
fn une_reponse_qui_n_est_pas_celle_d_easyactions_est_reconnue() {
    let server = FakeServer::start();
    let api = signed_in(&server);
    let failure_after = |answer| {
        server.answer("GET /api/orgs", answer);
        api.orgs().unwrap_err()
    };
    assert_eq!(failure_after(Answer::html(200)), ApiFailure::NotEasyActions);
    assert_eq!(
        failure_after(Answer::json(json!({ "hello": 1 }))),
        ApiFailure::NotEasyActions
    );
    assert_eq!(failure_after(Answer::html(404)), ApiFailure::NotEasyActions);
    // Un relais (Caddy, Nginx) devant un serveur arrêté : c'est bien la bonne adresse.
    assert_eq!(failure_after(Answer::html(502)), ApiFailure::Unreachable);
}

#[test]
fn une_redirection_n_est_jamais_suivie() {
    let server = FakeServer::start();
    server.answer(
        "GET /api/orgs",
        Answer::html(303).with_header("Location", "/elsewhere"),
    );
    assert_eq!(signed_in(&server).orgs(), Err(ApiFailure::NotEasyActions));
    assert_eq!(server.calls().len(), 1);
}

/// Le relais du réseau (`HTTPS_PROXY`…) se lit dans l'environnement : ce test se relance dans un autre
/// programme, qui en a un, et regarde ce que ce relais voit passer.
#[test]
fn le_relais_du_reseau_ne_voit_jamais_un_appel_a_cet_ordinateur() {
    const BEHIND_A_PROXY: &str = "EASYACTIONS_TEST_BEHIND_A_PROXY";
    if env::var_os(BEHIND_A_PROXY).is_some() {
        let server = FakeServer::start();
        server.answer("GET /api/session", Answer::json(session()));
        server.answer(VERIFY, Answer::done());
        let api = signed_in(&server);
        let direct = (api.session().is_ok(), api.verify(&code()));
        let elsewhere = ServerAddress::parse("https://actions.example.com").unwrap();
        let failure = ServerApi::new(elsewhere).session().err();
        assert_eq!(direct, (true, Ok(())));
        assert_eq!(failure, Some(ApiFailure::Unreachable));
        return;
    }
    let proxy = FakeServer::start();
    let this_test = "le_relais_du_reseau_ne_voit_jamais_un_appel_a_cet_ordinateur";
    let ended = Command::new(env::current_exe().unwrap())
        .args([this_test, "--exact"])
        .env(BEHIND_A_PROXY, "yes")
        .env("ALL_PROXY", proxy.address().origin())
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .output()
        .unwrap();
    let seen: Vec<_> = proxy.calls().into_iter().map(|call| call.route).collect();
    assert_eq!(seen, ["CONNECT actions.example.com:443"]);
    let said = String::from_utf8_lossy(&ended.stdout);
    assert!(ended.status.success(), "{said}");
}

#[test]
fn un_lancement_coupe_n_est_jamais_renvoye() {
    let server = FakeServer::start();
    server.answer("POST /api/dispatches", Answer::cut());
    assert_eq!(
        signed_in(&server).dispatch(&one_start()),
        Err(ApiFailure::Unreachable)
    );
    let sent =
        json!({ "targets": [{ "owner": "acme", "repo": "web", "workflowId": 7, "ref": "main" }] });
    let bodies: Vec<_> = server.calls().iter().map(|call| call.json()).collect();
    assert_eq!(bodies, [sent]);
}

#[test]
fn un_etat_plus_recent_que_l_application_se_lit_quand_meme() {
    let server = FakeServer::start();
    let runs = json!({ "runs": [run_in_state("held_by_policy")] });
    server.answer("GET /api/repos/acme/web/runs", Answer::json(runs));
    let body = signed_in(&server)
        .runs("acme", "web", &[9], "2026-12-27T10:00:00Z")
        .unwrap();
    assert_eq!(body.runs[0].status, RunStatus::Unrecognized);
}

#[test]
fn un_lancement_refuse_ou_incertain_se_distinguent() {
    let server = FakeServer::start();
    let api = signed_in(&server);
    let nothing_started_after = |answer| {
        server.answer("POST /api/dispatches", answer);
        api.dispatch(&one_start()).unwrap_err().is_certain_refusal()
    };
    assert!(nothing_started_after(Answer::refused(400, "bad_request")));
    assert!(nothing_started_after(Answer::refused(401, "unauthorized")));
    assert!(!nothing_started_after(Answer::refused(500, "internal")));
    assert!(!nothing_started_after(Answer::html(200)));
    assert!(!nothing_started_after(Answer::html(404)));
    assert!(!nothing_started_after(Answer::cut()));
}

#[test]
fn chaque_echec_dit_ce_qui_se_passe_et_quoi_faire() {
    let refused = |code, retry_after_seconds| {
        ApiFailure::Refused(Refusal {
            status: 429,
            code,
            retry_after_seconds,
            sso_url: None,
        })
    };
    let unreachable = ApiFailure::Unreachable;
    assert_eq!(unreachable.heading(), "EasyActions is unreachable");
    assert_eq!(
        unreachable.advice(),
        "Check your connection, then try again."
    );
    let limited = refused(ApiErrorCode::RateLimited, Some(61));
    assert_eq!(limited.heading(), "GitHub rate limit reached");
    assert_eq!(
        limited.advice(),
        "GitHub asks to wait about 2 min before the next request."
    );
    let locked = refused(ApiErrorCode::CodeLocked, None);
    assert_eq!(locked.advice(), "Try again in about 1 min.");
    let newer = refused(ApiErrorCode::Unrecognized, None);
    assert_eq!(newer.advice(), "Please try again in a moment.");
}
