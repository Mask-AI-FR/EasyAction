//! L'entrée, puis les dépôts.

use easyactions_desktop::config::{AddressProblem, Preferences};
use gpui_kit::{ScrollDelta, point, px, test::TestWindowExt};
use serde_json::json;

use super::{
    Scene, Studio,
    support::{
        answers::{ORGS, SESSION, VERIFY, list_repos, session, session_of},
        busy_org::fill_org,
        fake_server::Answer,
    },
};

impl Studio {
    pub fn ask_daily_code(&mut self) {
        let answer = Answer::json(session("octo-test", "verify"));
        self.server.answer(SESSION, answer);
        self.open();
    }

    pub fn open_busy_org(&mut self) {
        fill_org(&self.server);
        self.open();
    }
}

pub const ENTRANCE_SCENES: [Scene; 8] = [
    ("address-missing", |studio| {
        let startup = studio.computer.startup(Err(AddressProblem::Missing));
        studio.open_with(startup);
    }),
    ("unreachable", |studio| {
        studio.server.stop();
        studio.open();
    }),
    ("sign-in-again", |studio| {
        studio
            .server
            .answer(SESSION, Answer::refused(401, "unauthorized"));
        studio.open();
    }),
    ("waiting-for-browser", |studio| {
        studio
            .server
            .answer(SESSION, Answer::refused(401, "unauthorized"));
        studio.open();
        studio.click("sign-in");
    }),
    ("daily-code", |studio| {
        studio.ask_daily_code();
        studio.type_text("123");
    }),
    ("daily-code-refused", |studio| {
        studio.ask_daily_code();
        studio
            .server
            .answer(VERIFY, Answer::refused(400, "invalid_code"));
        studio.type_text("123456");
    }),
    ("recovery-code", |studio| {
        studio.ask_daily_code();
        studio.click("use-recovery-code");
        studio.type_text("abcde-fgh");
    }),
    ("two-factor-setup", |studio| {
        let answer = Answer::json(session("octo-test", "setup"));
        studio.server.answer(SESSION, answer);
        studio.open();
    }),
];

pub const WORK_SCENES: [Scene; 11] = [
    ("repositories", |studio| {
        let admin = session_of("octo-test", "admin", "verified");
        studio.server.answer(SESSION, Answer::json(admin));
        studio.open_busy_org();
    }),
    ("ticked-repositories", |studio| {
        studio.open_busy_org();
        for id in [1_u64, 2, 6] {
            studio.click(("tick", id));
        }
        studio.press("down");
        studio.press("down");
    }),
    ("arriving-rows", |studio| {
        studio.open_busy_org();
        let down = ScrollDelta::Pixels(point(px(0.), px(-200.)));
        studio.act_only(|window, cx| window.scroll("table", down, cx));
    }),
    ("branches", |studio| {
        studio.open_busy_org();
        studio.click(("branch", 2_u64));
    }),
    ("pipelines", |studio| {
        studio.open_busy_org();
        studio.click(("pipeline", 6_u64));
    }),
    ("filters", |studio| {
        studio.open_busy_org();
        studio.click("filters");
    }),
    ("none-found", |studio| {
        studio.open_busy_org();
        studio.press("ctrl-f");
        studio.type_text("nothing like this");
    }),
    ("out-of-date", |studio| {
        studio.open_busy_org();
        studio.click(("tick", 1_u64));
        studio.server.stop();
        studio.press("f5");
    }),
    ("refused", |studio| {
        let refusal = json!({
            "code": "sso_required",
            "message": "",
            "ssoUrl": "https://github.com/orgs/acme-cloud/sso",
        });
        let route = "GET /api/orgs/acme-cloud/repos";
        studio
            .server
            .answer(route, Answer::refused_with(403, refusal));
        studio.server.answer(ORGS, Answer::refused(502, "upstream"));
        studio.computer.remember(&Preferences {
            last_org: Some("acme-cloud".to_owned()),
            ..studio.computer.remembered()
        });
        studio.open();
    }),
    ("no-repository", |studio| {
        list_repos(&studio.server, "acme-cloud", &[]);
        studio.open();
    }),
    ("sign-out-failed", |studio| {
        studio.open();
        studio.server.stop();
        studio.click("sign-out");
    }),
];
