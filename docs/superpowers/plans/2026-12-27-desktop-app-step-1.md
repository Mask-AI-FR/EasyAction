# EasyActions desktop app, step 1: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** a native Linux app that signs in, asks the daily code, lists the repositories, starts pipelines
after the same confirmation as the website, and follows them live, in light and dark.

**Architecture:** the app (`desktop/`, Rust + gpui-kit) calls today's API through one file,
`server_api.rs`. The server gains two addresses for the sign-in. The data formats stay owned by
`domain/`: a script writes the Rust types and the examples that keep the shared rules identical.

**Tech Stack:** server unchanged (Bun, Hono 4.13.9, zod 4.6.6, TypeScript 5.9.3). App: Rust 1.100.1,
gpui-kit 1.1.0, ureq 3.6.1, serde 1.0.230, serde_json 1.0.157, jiff 1.1.1, sha2 0.11.3, base64 0.23.1,
getrandom 0.4.4.

**Spec:** `docs/superpowers/specs/2026-12-27-desktop-app-design.md`

This plan was written before the code. Some names changed while building: the design describes the app as
it was built.

## Global Constraints

- Every library pinned with `=`; `Cargo.lock` committed; no library beyond the list above; none on the server.
- Comments and test names in French, screen texts and docs in English.
- Only `desktop/src/server_api.rs` calls the server. No secret, cookie, token, login or repository name
  is ever printed or logged by the app.
- Nothing is started by a test. The tests talk to local fake servers only.
- Functions ≤ 50 lines, ≤ 4 parameters, files ≤ 400 lines; an exception carries a comment.
- Every failure path states its direction (open or closed) and why.
- The website keeps working as it does today: the existing 341 tests stay green, unchanged.
- No commit unless the maintainer asks for it.
- Checks: the documented gate, then in `desktop/`: `cargo fmt --check`,
  `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`.

## Review Focus

1. **The server stops while the app is open** (laptop asleep, restart): the list and the ticks stay, the
   row says it could not be read, "Try again" works. Test in task 8.
2. **Somebody else signs in after a session ended**: none of the first person's ticks, choices or runs are
   shown. Test in task 6.
3. **Run is pressed twice quickly** (double click, `Ctrl Enter` held): one single request leaves. Test in task 9.
4. **A branch name with `/`, `#`, `+`, `&` or accents**: the right branch is read and started. Test in task 4.
5. **The browser opens a silent extra connection to the app** (Chromium does this): the real answer is
   still read. Test in task 5.

---

### Task 1: the two sign-in addresses

**Files:**
- Create: `domain/desktopContract.ts`, `server/services/desktopSignIn.ts`, `server/routers/desktopAuth.ts`
- Modify: `server/auth/sessionCookie.ts`, `server/routers/auth.ts`, `server/schemas/api.schema.ts`, `server/app.ts`
- Test: `tests/unit/desktopSignIn.test.ts`

**Interfaces:**
- Consumes: `randomToken`, `codeChallengeOf`, `sameSecret` (`server/auth/pkce.ts`), `openSession`,
  `GitHubTokens.revokeQuietly`, `parseJsonBody`, `originGuard`.
- Produces, in `domain/desktopContract.ts`:
  - `DESKTOP_RETURN_PATH = "/signed-in"`
  - `interface DesktopTarget { port: number; challenge: string }`
  - `interface DesktopSessionRequest { code: string; verifier: string }`
  - `desktopReturnUrl(target: DesktopTarget, result: { code: string } | { error: LoginErrorCode }): string`
    → `http://127.0.0.1:<port>/signed-in?challenge=…&code=…` (or `&error=…`)
- Produces, on the server:
  - `OAuthFlow.desktop?: DesktopTarget`, sealed as the optional claim `dt: { p, c }`
  - `interface SignedInPerson { viewer; tokens: FreshTokens }` and
    `class DesktopSignIns { constructor(revoke: (accessToken: string) => Promise<void>, lifetimeMs = 60_000); issue(challenge: string, person: SignedInPerson): string; claim(code: string, verifier: string): Promise<SignedInPerson | null> }`
  - `AuthDeps.desktop: DesktopSignIns`
  - exported from `auth.ts`: `redirectToGitHub(c, deps, flow: Pick<OAuthFlow, "returnTo" | "desktop">)`,
    `grantSession(c, deps, person, route): Promise<void>`
  - zod: `DesktopStartQuery` (port 1024–65535, challenge of 43 base64url characters), `DesktopSessionBody`

- [x] **Step 1: write the failing tests** (same helpers as `oauthFlow.test.ts`)
  - « le départ renvoie vers GitHub avec le choix du compte » : `302`, `prompt` = `select_account`, `state`
    and `code_challenge` of 43 characters, flow cookie `HttpOnly`, `Max-Age=600`.
  - « un port ou un défi hors format est refusé » : for ports `80`, `70000`, `abc`, none, and challenges of
    42 characters, with `=`, none: `400 bad_request`, no cookie, no `Location`.
  - « le retour de GitHub ne pose aucune session et rend un code à l'application » : `303` to
    `http://127.0.0.1:43117/signed-in?challenge=<challenge>&code=<43 characters>`, no `pipliner_session`
    cookie, 0 row in `sessions`, 0 history action, and the session cookie the browser already had still
    answers `200` on `/api/session`.
  - « le bon vérificateur ouvre la session » : `204`, cookie `pipliner_session` `HttpOnly` with
    `Max-Age=2592000`, history `["session.create"]`, `/api/session` answers `secondFactor: "setup"`,
    `/api/orgs` answers `403 second_factor_required`.
  - « un code ne sert qu'une fois » : second claim `401 unauthorized`, one row in `sessions`.
  - « un mauvais vérificateur détruit le code et révoque le jeton » : `401`, one `DELETE` to the revocation
    address, then the right verifier gets `401` too.
  - « un code non réclamé expire et son jeton est révoqué » : `new DesktopSignIns(revoke, 20)`, after 60 ms
    `claim` is `null` and `revoke` was called once with the token.
  - « une panne de la révocation à l'expiration est journalisée, sans arrêter le serveur ».
  - « sans en-tête Origin, ou avec un autre, la réclamation est refusée et le code reste valable » : `403 forbidden_origin`, then the right call gets `204`.
  - « l'ancienne session de l'application est fermée » : claim sent with the old cookie, the old one gets `401`.
  - « refus sur GitHub, state différent, GitHub en panne, jeton sans fin : l'application reçoit la raison » :
    `error=denied`, `expired`, `github`, `config`, never a code.
  - « sans cookie de flux, le retour va à la page de connexion du site » : `/login?error=expired`.
  - « aucun jeton, code ou vérificateur dans le journal ».
- [x] **Step 2: run them, they fail** — `bun test tests/unit/desktopSignIn.test.ts`
- [x] **Step 3: write the contract, the schemas, the flow claim and `DesktopSignIns`.** Tickets are kept in
  a `Map` keyed by the SHA-256 of the code; `claim` deletes the ticket before comparing; one
  `setTimeout(…).unref()` per ticket.
- [x] **Step 4: write `desktopAuth.ts`, extend the callback, wire `app.ts`** (`/auth/desktop` mounted before
  `/auth`). `prompt=select_account` is added to the address returned by `authorizeUrl`, so
  `server/adapters/githubOAuth.ts` stays unchanged.
- [x] **Step 5: all green** — `bun test && bun run typecheck`

### Task 2: types and examples written by a script

**Files:**
- Create: `scripts/desktopTypes.ts`, `desktop/src/server_types.rs`, `desktop/tests/domain_examples.json`
- Test: `tests/unit/desktopTypes.test.ts`

**Interfaces:**
- Produces: `rustTypes(): string`, `domainExamples(): string`; `bun scripts/desktopTypes.ts` writes both files.
- Rust shape: interface → `struct` (`camelCase`), nested object → `struct <Parent><Field>`, string union →
  `enum` with `#[serde(other)] Unrecognized`, `T | null` and `field?` → `Option<T>`, `number` → `u64`,
  `DispatchOutcome` → `enum` tagged by `status`, `VerifyRequest` → untagged `enum`, string constant → `pub const`.
- Roots: `HealthBody ApiErrorBody SessionBody OrgsBody ReposBody BranchesBody WorkflowsBody LoginErrorCode
  DispatchRequestBody DispatchBody RunsBody VerifyRequest DesktopSessionRequest DESKTOP_RETURN_PATH`.
- Examples: `{ signals, polling, tracking, plans, queries, defaultOrgs }`, each entry `{ input…, result }`
  computed by `runSignalOf`, `nextPollSeconds`, `keepTracking`, `planDispatch`, `queryRepos`, `defaultOrgOf`.

- [x] **Step 1: failing tests** : « le fichier Rust est à jour », « les exemples sont à jour » (both compare
  with a fresh generation and name the command to run), « une forme que le générateur ne connaît pas
  l'arrête » (an intersection type throws).
- [x] **Step 2: run, they fail.**
- [x] **Step 3: write the generator** on the TypeScript compiler already in the repository. An unknown shape
  throws: no silent guess.
- [x] **Step 4: generate, run, green.** The Rust side compiles in task 3.

### Task 3: a window, its look and its settings

**Files:**
- Create: `desktop/Cargo.toml`, `Cargo.lock`, `assets/{fonts,brand}/*`, `assets/theme.json`,
  `src/{main,lib,config}.rs`, `src/screens/{mod,look,elements,frame}.rs`
- Test: `desktop/tests/config.rs`, `desktop/tests/look.rs`
- Modify: `.gitignore` (`desktop/target/`)

**Interfaces:**
- Produces, `config.rs`:
  - `ServerAddress::parse(&str) -> Result<ServerAddress, AddressProblem>`, `.origin() -> &str`, `.page(&str) -> String`
  - `enum AddressProblem { Missing, NotAnAddress, NotSecure }`
  - `Folders::from(read: impl Fn(&str) -> Option<String>) -> Option<Folders>` (`settings_file`, `memory_file`)
  - `server_address(from_env: Option<String>, settings_file: &Path) -> Result<ServerAddress, AddressProblem>`
  - `struct Preferences { theme, last_org, pipelines }`, `load(&Path)`, `save(&Path) -> io::Result<()>`, `forget_person()`
- Produces, `look.rs`: `AppAssets`, `apply_look(&mut App, ThemeChoice)`, `icon(name) -> Icon`
- Produces, `lib.rs`: `run()`, called by `main.rs`

- [x] **Step 1: failing tests**
  - address: https accepted; `http://127.0.0.1:8094`, `http://localhost:8094`, `http://[::1]:8094`
    accepted; `http://example.com`, `ftp://…`, `https://a@b`, `https://a/b`, empty: refused, each with its problem.
  - the environment wins over the file; only `APP_ORIGIN` is read; quotes are removed; no `.env` of the
    current folder is ever read.
  - preferences: missing, unreadable or malformed file → default; save then load gives the same value; the
    file has mode `0600`; `forget_person` keeps the theme only.
  - look: both themes load, and every text colour has a contrast of at least 4.5 on its background (3 for icons).
- [x] **Step 2: run, they fail.** **Step 3: write the code.** **Step 4: green, window opens.**

### Task 4: `server_api.rs`

**Files:** Create `desktop/src/server_api.rs`, `desktop/tests/support/mod.rs`, `desktop/tests/server_api.rs`

**Interfaces:**
- Produces:
  - `ServerApi::new(ServerAddress) -> ServerApi` (`Send + Sync`, blocking calls, shared in an `Arc`)
  - `session() orgs() repos(org) branches(owner, repo) workflows(owner, repo, branch) runs(owner, repo, &[u64], since) dispatch(&DispatchRequestBody) verify(&VerifyRequest) claim(&DesktopSessionRequest) sign_out()`, each `-> Result<_, ApiFailure>`
  - `cookie() -> Option<String>`, `use_cookie(Option<String>)`
  - `enum ApiFailure { Unreachable, NotEasyActions, Refused(Refusal) }`,
    `struct Refusal { status: u16, code: ApiErrorCode, retry_after_seconds: Option<u64>, sso_url: Option<String> }`
  - `ApiFailure::gate() -> Option<Gate>` with `enum Gate { SignIn, DailyCode }`; `heading()`, `advice()` (texts of
    `errorCopy`, `app/services/api-client.ts`)
  - `FakeServer` in `tests/support`: a real HTTP server on a free port, `answer(method, path, status, body)`, `calls()`, `stop()`
- Reads wait 30 s at most, a start 250 s; redirects are never followed; nothing is ever sent twice.

- [x] **Step 1: failing tests** : cookie sent back and replaced after the daily code; `Origin` on every POST;
  `feature/été#1+a&b` reaches the server as that exact branch; `401` → `Gate::SignIn`; `403 second_factor_required`
  → `Gate::DailyCode`; `403 forbidden` → no gate; `429` keeps its delay; `500` without our body, HTML with `200`,
  and a `303` → `NotEasyActions`; closed port → `Unreachable`; a server that cuts the connection during a start →
  `Unreachable` and exactly one request received; an unknown state in a run is read, not refused.
- [x] **Step 2: run, they fail.** **Step 3: write.** **Step 4: green.**

### Task 5: sign-in in the browser

**Files:** Create `desktop/src/sign_in.rs`, `desktop/assets/signed-in.html`, `desktop/tests/sign_in.rs`

**Interfaces:**
- Produces:
  - `SignInAttempt::begin() -> io::Result<SignInAttempt>`, `.page(&ServerAddress) -> String`,
    `.wait(self, BackgroundExecutor) -> impl Future<Output = Result<DesktopSessionRequest, SignInFailure>>`
  - `enum SignInFailure { TooLate, Refused(LoginErrorCode), NoPort, Server(ApiFailure) }`, `.message() -> String`
  - `trait SecretStore { read, write, delete }` (tasks of gpui), `SystemSecrets`; key `easyactions:<origin>`,
    user `session`, value the whole `name=value` cookie. The tests bring their own store, because gpui's test
    platform keeps nothing.
- Dropping the future stops the wait and frees the port.

- [x] **Step 1: failing tests** : the page carries port and challenge, never the verifier; the right answer gives
  code + verifier and the browser gets a `200` page with `Cache-Control: no-store` and a CSP without scripts;
  another challenge, another path, a `POST` → `404` and the wait goes on; `error=denied` → `Refused(Denied)`;
  a silent connection opened first does not block the real one; nothing after 10 minutes → `TooLate`; dropped
  → the port is free again; it listens on `127.0.0.1` only.
- [x] **Step 2: run, they fail.** **Step 3: write.** **Step 4: green.**

### Task 6: frame, sign-in screen, daily code screen

**Files:** Create `desktop/src/screens/{sign_in,daily_code,notice}.rs`; modify `frame.rs`; test `desktop/tests/frame.rs`

**Interfaces:**
- Consumes: tasks 3 to 5.
- Produces: `Frame::new(Startup, &mut Window, &mut Context<Frame>)`, with
  `struct Startup { address: Result<ServerAddress, AddressProblem>, folders: Option<Folders>, secrets: Rc<dyn SecretStore> }`;
  `enum Stage { Connecting, Notice(..), SignIn, DailyCode, Work }`; `Memory` (entity: preferences + file).

- [x] **Step 1: failing tests**, on a `FakeServer` and through real clicks and keys:
  - no address → names the file to fill in; server stopped → "Try again" works once it is back;
    `503 setup_required` → button to `/setup`.
  - kept session → straight to the repositories, no browser; refused session → sign-in, the secret is erased.
  - sign-in button → browser opened on `/auth/desktop/start`, "Waiting for your browser"; Cancel → back.
  - after the browser: the secret is stored, the daily code is asked; six digits are sent without a button;
    wrong code → message and empty field; recovery code accepted; `setup` → link to the website and "I have set it up".
  - secret storage refused → the app works and says that sign-in will be asked again next time.
  - session ended while working → sign-in with the reason; same person → ticks still there; **another
    person → nothing left from the first one**.
  - sign out → server called, secret and choices erased; server unreachable → stays signed in and says so.
  - left bar: the organizations, the last one opened chosen again at the next start; the links open the
    website's dashboard and account pages; the settings link is there for administrators only.
  - light/dark: follows the system until the button is used, then the choice is kept, sign-out included.
- [x] **Step 2: run, they fail.** **Step 3: write.** **Step 4: green.**

### Task 7: what starts, how it is followed

**Files:** Create `desktop/src/{run_plan,run_tracker}.rs`, `desktop/src/screens/repositories/query.rs`; test `desktop/tests/domain_rules.rs`

**Interfaces:**
- Produces, `run_plan.rs`: `RepoKey { owner, name }`, `Ticked { repo, default_branch, branch }`,
  `Selection` (keeps the order), `chosen_pipeline(&[WorkflowSummary], Option<u64>) -> Option<&WorkflowSummary>`,
  `plan_runs(&[Ticked], workflows_of, remembered_of, max) -> RunPlan { items, default_branch_count, empty, unchosen, unreadable, over_limit }`
- Produces, `run_tracker.rs`: `next_check_seconds(min, repos, failures)`, `keeps_tracking(&TrackingState)`,
  `run_view(Option<&RunSummary>) -> RunView { signal, label }`, entity `RunTracker` with `follow`, `in_progress`,
  `latest_for`, `forget`, event `TrackerEvent::{ Finished(RepoKey), Interrupted(Gate) }`
- Produces, `query.rs`: `RepoQuery`, `query_repos(&[RepoSummary], &RepoQuery) -> Vec<usize>`

- [x] **Step 1: failing tests** : replay every entry of `domain_examples.json`; tracker on a `FakeServer`: one
  request per repository and per check, `since` 10 minutes before the start, stops when all is finished,
  "Status unknown" after 3 failures or after the maximum time, never a guessed success.
- [x] **Step 2: run, they fail.** **Step 3: write.** **Step 4: green.**

### Task 8: repositories

**Files:** Create `desktop/src/screens/repositories/{mod,book,table,toolbar,branch_list}.rs`; test `desktop/tests/repositories.rs`

**Interfaces:**
- Produces: `Repositories::new(Arc<ServerApi>, Entity<Memory>, Entity<RunTracker>, …)`, `open_org(org)`,
  `refresh()`, event `RepositoriesEvent::{ Interrupted(Gate), Start(Vec<Ticked>) }`; `RepoBook` (entity: list,
  branches, pipelines, ticks, 4 reads at a time).

- [x] **Step 1: failing tests**
  - 1,000 repositories: only the visible rows are read, never more than 4 at the same time.
  - one active pipeline → chosen by itself; several → "Choose a pipeline"; the choice is remembered after a restart.
  - the branch list is read when opened, filtered by typing, default branch first; another branch reads its pipelines again.
  - ticks: one row, the header (all the matching rows), `Space`, Clear; changing organization clears them.
  - search, visibility, language, archived, sort: same results as the website (task 7 examples).
  - half-screen window (940 px): the last run is visible, nothing is cut without "…".
  - `Ctrl F` puts the cursor in the search, `F5` reads everything again, the age of the data follows.
  - **server stopped in the middle: list and ticks stay, the row says "Unavailable", retry works.**
  - first 500 of 700 repositories → said on screen.
- [x] **Step 2: run, they fail.** **Step 3: write.** **Step 4: green.**

### Task 9: confirmation, start, results

**Files:** Create `desktop/src/screens/{confirmation,results}.rs`; test `desktop/tests/runs.rs`

**Interfaces:**
- Consumes: `plan_runs`, `RunTracker`, `ServerApi::dispatch`. Texts and warnings: `app/components/repos/dispatch-confirm.ts`.
- Produces: `Confirmation::open(RunPlan, …)`, `Results::open(…)`.

- [x] **Step 1: failing tests**
  - every item listed with file and branch; each warning appears in its case only.
  - default branch → the button stays off until the organization's exact name is typed.
  - over the limit, or nothing to start → the button stays off.
  - **pressed twice → one request.** The body is exactly the list shown.
  - `4xx` → "Nothing was started"; no answer → "check GitHub before running them again", and nothing is sent again.
  - after the answer: ticks cleared, live states, link opened on GitHub, `Esc` closes, the status bar opens it again.
  - the last-run column of the list shows the live state, then the final one.
- [x] **Step 2: run, they fail.** **Step 3: write.** **Step 4: green.**

### Task 10: pictures, CI, documentation

**Files:** Create `desktop/tests/pictures/`; modify `.github/workflows/ci.yml`, `README.md`,
`docs/ARCHITECTURE.md`, `docs/SECURITY.md`, `.claude/rules/pipliner.md`

- [x] **Step 1:** each screen drawn off screen in light and dark, at 1180 and 940 px; the test fails when a
  picture is empty or light equals dark; with `EASYACTIONS_PICTURES=<folder>` it keeps the files.
- [x] **Step 2:** look at every picture, fix what is not right, then try the real window.
- [x] **Step 3:** CI job `desktop` on `ubuntu-latest`: system packages, the Rust version read from `Cargo.toml`, the three checks.
- [x] **Step 4:** documents: how to start the app, the two addresses, what is kept on the computer, the exception
  to CLAUDE.md §6.1, the new checks (same words in README, rules and CI).
- [x] **Step 5:** the whole gate and the three Rust checks, then a fresh review of the whole change, then report.
