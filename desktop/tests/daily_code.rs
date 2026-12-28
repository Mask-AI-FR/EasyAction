//! Le code du jour, tel que la personne le tape, le colle ou le remplace.

mod support;

use gpui_kit::TestAppContext;
use serde_json::json;
use support::{
    answers::{SESSION, SIGN_OUT, VERIFY, ready_server, session, signed_out_server, with_cookie},
    app::{TestApp, org},
    computer::{Computer, Vault},
    fake_server::{Answer, FakeServer},
};

const WELCOME: &str =
    "Run and follow the GitHub Actions pipelines of your organizations, in one place.";
const KEPT: &str = "pipliner_session=kept-session";
const ENDED: &str = "Your session has ended. Please sign in again.";

fn is_working(app: &mut TestApp) -> bool {
    app.has(org("acme-cloud"))
}

/// Une session gardée, dont le code du jour manque.
fn open_at_daily_code<'a>(
    server: &FakeServer,
    computer: &Computer,
    cx: &'a mut TestAppContext,
) -> TestApp<'a> {
    server.answer(SESSION, Answer::json(session("octo-test", "verify")));
    computer.vault.put(server, KEPT);
    let mut app = computer.open_app(server, cx);
    app.assert_reads("Enter today's code");
    app
}

#[gpui_kit::test]
fn six_chiffres_suffisent(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = Computer::new();
    let mut app = open_at_daily_code(&server, &computer, cx);
    server.answer(SESSION, Answer::json(session("octo-test", "verified")));
    app.type_text("12345");
    assert!(server.calls_to(VERIFY).is_empty());
    app.type_text("6");
    assert_eq!(
        server.calls_to(VERIFY)[0].json(),
        json!({ "code": "123456" })
    );
    assert!(is_working(&mut app));
    let held = computer.vault.held(&server);
    assert_eq!(held.as_deref(), Some("pipliner_session=verified-session"));
}

#[gpui_kit::test]
fn un_code_colle_part_tout_seul(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = Computer::new();
    let mut app = open_at_daily_code(&server, &computer, cx);
    for not_a_code in ["", "12345", "+33 1 23 45 67 89"] {
        app.paste(not_a_code);
    }
    assert!(server.calls_to(VERIFY).is_empty());
    server.answer(SESSION, Answer::json(session("octo-test", "verified")));
    app.paste("Your code: 123 456\n");
    assert_eq!(
        server.calls_to(VERIFY)[0].json(),
        json!({ "code": "123456" })
    );
    assert!(is_working(&mut app));
}

#[gpui_kit::test]
fn un_code_refuse_vide_le_champ_et_dit_quoi_faire(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = Computer::new();
    let mut app = open_at_daily_code(&server, &computer, cx);
    let refusals = [
        (
            Answer::refused(400, "invalid_code"),
            "Check that your phone shows the right time, then type the new code.",
        ),
        (
            Answer::refused_with(
                429,
                json!({ "code": "code_locked", "message": "", "retryAfterSeconds": 290 }),
            ),
            "Try again in about 5 min.",
        ),
        (Answer::cut(), "Check your connection, then try again."),
    ];
    for (answer, advice) in refusals {
        server.answer_once(VERIFY, answer);
        app.type_text("000000");
        app.assert_reads(advice);
    }
    // Le champ est vide et prêt : on retape, sans rien effacer ni recliquer.
    server.answer(SESSION, Answer::json(session("octo-test", "verified")));
    app.type_text("123456");
    let sent = server.calls_to(VERIFY);
    assert_eq!(sent.len(), 4);
    assert_eq!(sent[3].json(), json!({ "code": "123456" }));
    assert!(is_working(&mut app));
}

#[gpui_kit::test]
fn un_code_de_secours_est_accepte(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = Computer::new();
    let mut app = open_at_daily_code(&server, &computer, cx);
    app.click("use-recovery-code");
    app.type_text(" abcd");
    app.press("enter");
    assert!(server.calls_to(VERIFY).is_empty(), "too short to be one");
    app.type_text("e-fghij ");
    server.answer(SESSION, Answer::json(session("octo-test", "verified")));
    app.press("enter");
    let sent = server.calls_to(VERIFY)[0].json();
    assert_eq!(sent, json!({ "recoveryCode": "abcde-fghij" }));
    assert!(is_working(&mut app));
}

#[gpui_kit::test]
fn on_revient_du_code_de_secours_au_code_du_telephone(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = Computer::new();
    let mut app = open_at_daily_code(&server, &computer, cx);
    app.click("use-recovery-code");
    app.assert_reads("Recovery code");
    app.click("use-app-code");
    app.type_text("123456");
    assert_eq!(
        server.calls_to(VERIFY)[0].json(),
        json!({ "code": "123456" })
    );
}

#[gpui_kit::test]
fn sans_application_d_authentification_le_site_la_met_en_place(cx: &mut TestAppContext) {
    let server = ready_server();
    server.answer(SESSION, Answer::json(session("octo-test", "setup")));
    let computer = Computer::with(Vault::holding(&server, KEPT));
    let mut app = computer.open_app(&server, cx);
    app.assert_reads("Protect your account");
    app.click("open-website");
    assert_eq!(
        app.cx.opened_url(),
        Some(server.address().page("/two-factor"))
    );
    app.click("setup-done");
    app.assert_reads("EasyActions does not see it yet.");
    server.answer(SESSION, Answer::json(session("octo-test", "verify")));
    app.click("setup-done");
    app.assert_reads("Enter today's code");
}

#[gpui_kit::test]
fn avant_le_code_on_peut_se_deconnecter(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = Computer::new();
    let mut app = open_at_daily_code(&server, &computer, cx);
    server.answer_once(SIGN_OUT, Answer::cut());
    app.click("sign-out");
    app.assert_reads("Sign-out failed. Please try again.");
    assert_eq!(computer.vault.held(&server).as_deref(), Some(KEPT));
    app.click("sign-out");
    app.assert_reads(WELCOME);
    app.assert_hides(ENDED);
    assert_eq!(computer.vault.held(&server), None);
}

#[gpui_kit::test]
fn une_session_finie_pendant_le_code_revient_a_la_connexion(cx: &mut TestAppContext) {
    let server = ready_server();
    let computer = Computer::new();
    let mut app = open_at_daily_code(&server, &computer, cx);
    server.answer(VERIFY, Answer::refused(401, "unauthorized"));
    app.type_text("123456");
    app.assert_reads(ENDED);
    assert_eq!(computer.vault.held(&server), None);
}

#[gpui_kit::test]
fn le_cookie_du_code_du_jour_remplace_celui_de_la_connexion(cx: &mut TestAppContext) {
    let server = signed_out_server();
    let computer = Computer::new();
    let mut app = computer.open_app(&server, cx);
    app.click("sign-in");
    server.answer(SESSION, Answer::json(session("octo-test", "verify")));
    app.come_back_from_browser("code=one-time");
    server.answer(VERIFY, with_cookie(Answer::done(), "after-code"));
    server.answer(SESSION, Answer::json(session("octo-test", "verified")));
    app.type_text("123456");
    assert!(is_working(&mut app));
    let last = server.calls().pop().expect("a call");
    assert_eq!(last.header("cookie"), Some("pipliner_session=after-code"));
}
