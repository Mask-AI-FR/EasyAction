# EasyActions desktop app: design

The maintainer approved the approach and **step 1** on 27 December 2026. This page describes step 1 as it
was built; steps 2 and 3 are only listed, and each needs its own yes.

## 1. Why

People find EasyActions useful but do not like using it, so they still go to GitHub to follow and fix
their pipelines. The goal is an app they like to open: fast, calm, made for one screen, with everything
needed to start and follow pipelines.

| Step | Content | State |
|---|---|---|
| 1 | sign-in, daily code, repositories, run with the same confirmation, live follow-up, light and dark | approved |
| 2 | every run of the organization, stop, re-run, logs, a form for workflow inputs | not approved yet |
| 3 | dashboard, saved groups, notifications, `Ctrl K` search, the app inside the Linux packages | not approved yet |

**Goals for step 1**

- Everything needed to run pipelines and follow them, without opening GitHub.
- The same safety as the website. Nothing starts without the full list being shown and confirmed.
- One look, in light and dark, readable in a half-screen window.

**Not in step 1**

- The website stays as it is. It keeps the first setup, the admin pages, the dashboard, the account page
  and phones. The app has links to those pages.
- Several workflows of the same repository in one run (the website can do it).
- Windows and macOS.
- Packages: step 1 runs from the source tree.

## 2. Approaches

| Approach | For | Against |
|---|---|---|
| **A. A native app that uses today's server (chosen)** | real desktop speed and look; the server keeps the tokens, the daily code and the history | a second user interface, in a second language |
| B. Restyle the web app | one interface, one language | gpui-kit cannot be used: its web build is a demonstration, not made to ship |
| C. A native app that talks to GitHub alone | no server to run | loses the daily code, the history, the admin pages and the shared limits; tokens on every computer |

A was tried first with a throwaway window on the maintainer's computer: 41 MB program, open in about
0.3 s, 0 % of the processor when idle, correct in light and dark.

## 3. How the parts fit

```
 desktop/ (Rust, gpui-kit)                         EasyActions server (unchanged API)
 ┌───────────────────────────┐   https or loopback  ┌──────────────────────────────────┐
 │ screens/     what you see │                      │ /auth/desktop/start     NEW      │
 │ run_plan.rs  what starts  │                      │ /auth/desktop/session   NEW      │
 │ run_tracker  follow-up    │                      │ /auth/callback          extended │
 │ server_api.rs ────────────┼─────────────────────▶│ /api/*                  as today │
 └───────────────────────────┘                      └──────────────────────────────────┘
```

- `server_api.rs` is the only file that calls the server. The app never talks to GitHub and never sees a
  GitHub token.
- **`domain/` keeps its role of single owner.** `scripts/desktopTypes.ts` reads the TypeScript contracts
  with the TypeScript compiler and writes `desktop/src/server_types.rs`. A test fails when that file is
  out of date.
- **Rules written twice, on purpose.** Five rules must also run in the app: which workflow starts
  (`domain/dispatchPlan.ts`), how often to check a run (`domain/pollingPolicy.ts`), what a run's state is
  called (`domain/runStatus.ts`), search and filters (`domain/repoQuery.ts`), and which organization opens
  first (`domain/defaultOrg.ts`). The same script writes examples of their results, computed by the
  TypeScript code, into `desktop/tests/domain_examples.json`; the Rust tests replay them. A rule changed on
  one side only fails a test. This is a written exception to CLAUDE.md §6.1.

## 4. Sign-in

GitHub refuses to be shown inside other apps, and the normal browser already knows the person. So the
app uses the browser and gets the session back on the same computer (RFC 8252, loopback address).

```
 app                         browser                     server                 GitHub
  │ verifier, challenge         │                          │                       │
  │ listens on 127.0.0.1:port   │                          │                       │
  │── opens ───────────────────▶│ /auth/desktop/start ────▶│                       │
  │                             │◀──────── 302 ────────────│                       │
  │                             │── choose the account ────┼──────────────────────▶│
  │                             │ /auth/callback ─────────▶│── tokens, person ────▶│
  │◀── 127.0.0.1:port?code=… ───│◀──────── 303 ────────────│ one-time code, 60 s   │
  │── POST /auth/desktop/session {code, verifier} ────────▶│                       │
  │◀──────────────── 204 + session cookie ─────────────────│ session opened now    │
```

**The two new addresses**

| Address | What it does |
|---|---|
| `GET /auth/desktop/start?port=&challenge=` | checks the two values, then the normal GitHub sign-in, with GitHub's account choice always shown (`prompt=select_account`) |
| `POST /auth/desktop/session` | body `{code, verifier}`; `204` with the session cookie, or `401` |

**Rules**

- The server sends the browser only to `http://127.0.0.1:<port>/signed-in`. Nothing else in the address
  can be chosen, so it cannot be used to send people to another site.
- The code works once, for 60 seconds, and only with the verifier, which never leaves the app. A wrong
  verifier destroys the code.
- The browser that signs in gets **no** session for the website, and its own session is untouched.
- The session is opened only when the app asks for it. Until then the GitHub tokens wait in memory. If
  nobody asks in 60 seconds, they are revoked and forgotten: no session nobody holds.
- `prompt=select_account` means nobody can be signed in to the app by a link alone: a click on GitHub's
  page is always needed. And a new session still opens nothing before the daily code.
- The app compares the `challenge` that comes back with its own: another page of this computer cannot
  push a false answer.
- Asking the server again and again ("polling") was rejected: a link sent to somebody would have given
  their session to the sender.

**What the app keeps on the computer**

| What | Where | Erased |
|---|---|---|
| the session cookie (a random id) | the system's secret storage (Secret Service); in memory only when there is none | sign-out, or when the server refuses it |
| last organization, chosen pipelines, light or dark | `~/.local/share/easyactions/desktop.json` | the first two at sign-out and at the end of the session, as on the website |

No login, name or e-mail is written. "Delete my data" on the website ends the session on the server; the
app then forgets the rest at its next call.

**The server's address** comes from `APP_ORIGIN`: the environment first, then
`~/.config/easyactions/env`, the file installed copies already have. It must be https, or http on this
computer.

## 5. Screens

- **Frame.** Title bar with the logo, the organization, light/dark and the window's buttons: the app draws
  its own frame, so there is only one bar. On the left: the organizations, then links to the website
  (dashboard, account, settings for admins), then the person and "Sign out". At the bottom: the connection,
  what was started from the app, the age of the data. The gear of the logo is the engine: it turns while a
  pipeline runs, and it is the only sign of waiting.
- **Sign-in.** One button. While the browser is open: "Waiting for your browser", and Cancel.
- **Daily code.** Six digits, sent when complete. A link switches to a recovery code. Somebody without an
  authenticator app is sent to the website, then comes back.
- **Repositories.** Search, filters, sort, refresh. One row per repository: tick, name, branch, pipeline,
  last run. Rows load as they appear, four at a time. Columns shrink with the window, and the last run
  always stays visible. While its row is on screen, a run that is not finished is read again by itself:
  every minute at first, then less often the longer it lasts, at least every ten minutes, and soon after
  the computer wakes up.
- **Confirmation.** Every pipeline that will start, with its file and branch, and the same warnings as the
  website. When one of them is on a default branch, the organization's name must be typed, and the button
  is red. When the last start of one of them was never confirmed, the window says so first.
- **Results.** They take the place of the question in the same window, so a second press finds no button
  to press. One line per pipeline, with its live state and a link to GitHub. The window can be closed;
  the count stays in the status bar and opens it again. The last-run column follows too. The next start
  keeps only the lines of runs that are not finished and of starts that nobody confirmed.

Keys: `Ctrl F` search, `Space` tick the row, `Ctrl Enter` ask to run, `F5` refresh, `Esc` close. `Enter`
starts pipelines only once the organization's name is typed. When there is no name to type it cancels: a
key held down must not answer the question it opened. For the same reason, the Run button of that question
stays off for one second: a double click must not answer it.

## 6. When something fails

| Failure | What happens | Direction |
|---|---|---|
| no server address, or not https | the app says which file to fill in | closed |
| server unreachable, or something else answers there | message and "Try again" | closed |
| sign-in refused, too slow, code wrong or already used | back to sign-in with the reason | closed |
| the session ended (`401`) | back to sign-in; the ticks are kept in memory | closed |
| the daily code is asked again (`403`) | the code screen, then back to the same place | closed |
| no secret storage on this computer | the app works; sign-in is asked again next time, and it says so | open |
| `desktop.json` unreadable or refused | nothing is remembered; a repository with several pipelines asks again | open |
| workflows of one repository unreadable | nothing starts there, and the confirmation names it | closed |
| several pipelines and none chosen | nothing starts there, and the confirmation names it | closed |
| a start is refused (`4xx`) | "Nothing was started", with the reason; the ticks stay | closed |
| no answer to a start, or one the app does not understand | "Unconfirmed: check GitHub"; never sent again. It is unticked, so the next start does not take it along, and asking for it again brings a reminder | closed |
| the session ends while a start is being sent | the answer still counts; nothing is sent twice | closed |
| the session ends while pipelines run | the follow-up stops, then checks at once after the sign-in | closed |
| three missed checks in a row | "Status unknown" and the link for the runs those checks could not read, never an assumed result. The app keeps checking, more slowly: with the default settings, after 1 minute, then 2, 4, 8, and every 10. The first check that works brings back the states and the normal pace | open, read only |
| runs followed for longer than the administrator's limit | the app keeps checking, once a minute at most. A run that a check cannot confirm says "Status unknown" | open, read only |

## 7. Tests

- **Server:** `tests/unit/desktopSignIn.test.ts`, with the existing fake GitHub: the full sign-in, and every
  refusal (bad port or challenge, code reused, late, with another verifier, without `Origin`).
- **Generated files:** `tests/unit/desktopTypes.test.ts` compares them with a fresh generation.
- **App:** the rules on the generated examples; the API and the sign-in against a real local HTTP server;
  each screen in gpui's test window, whose clock the tests move, so hours without anybody are tested too;
  plus pictures in light and dark drawn off screen.
- No test starts a real workflow.

## 8. Libraries

Exact versions, for the app only: gpui-kit 1.1.0, ureq 3.6.1, serde 1.0.230, serde_json 1.0.157, jiff
1.1.1, sha2 0.11.3, base64 0.23.1, getrandom 0.4.4. Rust 1.100.1. Six of the eight are already used by
gpui-kit itself. The server gets no new library. Fonts: Inter and JetBrains Mono, under the SIL Open Font
License 1.1, whose text ships beside them.

Building on Linux needs a C compiler and the development files of Wayland, xkbcommon and XCB. Running needs
a Vulkan driver; without one, the browser window of today remains.

## 9. Calls made without asking

These are the author's choices; each is easy to change.

1. The list of organizations sits on the left instead of a menu, because step 1 has no other page to list.
2. The branch list is read when it is opened, not for every row: one third fewer GitHub requests.
3. No pages in the table: it scrolls through all repositories.
4. The app asks to sign in again when no secret storage is available, rather than write the session to a
   file.
5. After a start, only what was sent, or may have been, is unticked. The website clears the whole
   selection.
6. The last-run column shows the newest run by GitHub's own numbering. For the same run it shows the
   answer read last.
7. The app follows its runs even when its window is not in front, and until they end. The website pauses
   when its tab is hidden, and stops where the app only slows down (§6).
8. One start at a time: the button waits for the answer to the previous one.
9. Messages stay on screen, where the action was. No pop-up that disappears by itself.
10. A run started elsewhere is read again while its row is on screen, until it is finished. The website
    reads it when its page opens: a page is reloaded often, this window stays open all day.
11. The Run button stays off for one second when no name has to be typed. The website has no such wait.
