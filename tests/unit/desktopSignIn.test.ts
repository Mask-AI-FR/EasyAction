import "../support/testEnv.ts";
import { afterAll, afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { FakeGitHub } from "../support/fakeGithub.ts";
import { FAKE_OWNER, FAKE_TOKENS, signInDirectly } from "../support/sessions.ts";
import type { ApiErrorBody, SessionBody } from "../../domain/apiContract.ts";
import { buildApp } from "../../server/app.ts";
import { codeChallengeOf, randomToken } from "../../server/auth/pkce.ts";
import { DesktopSignIns } from "../../server/services/desktopSignIn.ts";

/**
 * Connexion de l'application de bureau (`/auth/desktop/*`) : le navigateur se connecte chez GitHub, puis
 * remet un code à usage unique à l'application, sur ce même ordinateur ; elle seule peut l'échanger.
 */
const github = new FakeGitHub();
const env = github.env();
const connection = github.settings();
const db = github.database();
const app = buildApp(env, db);
const TOKEN_PATH = "/login/oauth/access_token";
const REVOKE_PATH = `/applications/${connection.clientId}/token`;
const GRANTED = {
  access_token: "ghu_not-a-real-token",
  token_type: "bearer",
  expires_in: 28_800,
  refresh_token: "ghr_not-a-real-refresh-token",
  refresh_token_expires_in: 15_897_600,
};
const PORT = 43_117;
const VERIFIER = randomToken();
const CHALLENGE = codeChallengeOf(VERIFIER);
const VALID_START = `port=${PORT}&challenge=${CHALLENGE}`;

const sessionCount = () => db.query("SELECT 1 FROM sessions").all().length;
const actions = () => db.query<{ action: string }, []>("SELECT action FROM audit_events ORDER BY id").all().map((row) => row.action);

let logged: string[] = [];

beforeEach(() => {
  github.reset();
  db.run("DELETE FROM users");
  db.run("DELETE FROM audit_events");
  logged = [];
  const capture = (chunk: unknown) => {
    logged.push(String(chunk));
    return true;
  };
  spyOn(process.stdout, "write").mockImplementation(capture);
  spyOn(process.stderr, "write").mockImplementation(capture);
});

afterEach(() => {
  spyOn(process.stdout, "write").mockRestore();
  spyOn(process.stderr, "write").mockRestore();
});

afterAll(() => github.stop());

function cookieHeader(response: Response, name: string): string {
  return response.headers.getSetCookie().find((cookie) => cookie.startsWith(`${name}=`)) ?? "";
}

function cookieValue(response: Response, name: string): string {
  return /^[^=]+=([^;]*)/.exec(cookieHeader(response, name))?.[1] ?? "";
}

function githubAnswers(token: object = GRANTED): void {
  github.respond("POST", TOKEN_PATH, () => Response.json(token));
  github.respond("GET", "/user", () => Response.json({ id: 42, login: "octo-test", avatar_url: FAKE_OWNER.avatarUrl }));
  github.respond("DELETE", REVOKE_PATH, () => new Response(null, { status: 204 }));
}

/** `GET /auth/desktop/start` : ce que l'application ouvre dans le navigateur. */
async function begin(query = VALID_START) {
  const response = await app.request(`/auth/desktop/start?${query}`);
  const location = response.headers.get("location");
  return {
    response,
    location,
    flow: cookieValue(response, "pipliner_oauth"),
    state: location ? (new URL(location, env.appOrigin).searchParams.get("state") ?? "") : "",
  };
}

/** Retour de GitHub dans le navigateur ; `browserSession` : la session du site que ce navigateur a déjà. */
async function comeBack(query: string, flow: string, browserSession?: string): Promise<Response> {
  const cookies = [`pipliner_oauth=${flow}`, ...(browserSession ? [`pipliner_session=${browserSession}`] : [])];
  return app.request(`/auth/callback?${query}`, { headers: { Cookie: cookies.join("; ") } });
}

/** Du départ au code remis à l'application. */
async function obtainCode(browserSession?: string) {
  githubAnswers();
  const { flow, state } = await begin();
  const response = await comeBack(`code=code-123&state=${state}`, flow, browserSession);
  const address = new URL(response.headers.get("location") ?? "", env.appOrigin);
  return { response, address, code: address.searchParams.get("code") ?? "" };
}

async function claim(body: unknown, headers: Record<string, string> = { Origin: env.appOrigin }): Promise<Response> {
  return app.request("/auth/desktop/session", {
    method: "POST",
    headers: { "Content-Type": "application/json", ...headers },
    body: JSON.stringify(body),
  });
}

const errorCodeOf = async (response: Response) => ((await response.json()) as ApiErrorBody).detail.code;
const asSession = (cookie: string) => ({ headers: { Cookie: `pipliner_session=${cookie}` } });

describe("départ de la connexion", () => {
  test("renvoie vers GitHub, avec le choix du compte toujours affiché", async () => {
    const { response, location, flow } = await begin();
    expect(response.status).toBe(302);
    const target = new URL(location ?? "");
    expect(`${target.origin}${target.pathname}`).toBe(`${github.url}/login/oauth/authorize`);
    // Sans ce choix, un simple lien suffirait à connecter quelqu'un, sans un seul clic de sa part.
    expect(target.searchParams.get("prompt")).toBe("select_account");
    expect(target.searchParams.get("client_id")).toBe(connection.clientId);
    expect(target.searchParams.get("redirect_uri")).toBe(`${env.appOrigin}/auth/callback`);
    expect(target.searchParams.get("state")).toHaveLength(43);
    expect(target.searchParams.get("code_challenge")).toHaveLength(43);
    expect(target.searchParams.get("code_challenge")).not.toBe(CHALLENGE);
    expect(flow).not.toBe("");
    expect(cookieHeader(response, "pipliner_oauth")).toContain("HttpOnly");
    expect(cookieHeader(response, "pipliner_oauth")).toContain("Max-Age=600");
  });

  test.each([
    ["port réservé au système", `port=80&challenge=${CHALLENGE}`],
    ["port trop grand", `port=70000&challenge=${CHALLENGE}`],
    ["port qui n'est pas un nombre", `port=abc&challenge=${CHALLENGE}`],
    ["port suivi d'une adresse", `port=${encodeURIComponent("4311@evil.example")}&challenge=${CHALLENGE}`],
    ["port absent", `challenge=${CHALLENGE}`],
    ["défi trop court", `port=${PORT}&challenge=${CHALLENGE.slice(1)}`],
    ["défi hors alphabet", `port=${PORT}&challenge=${CHALLENGE.slice(1)}%3D`],
    ["défi absent", `port=${PORT}`],
  ])("%s : refusé, aucune connexion commencée", async (_case, query) => {
    const { response, location, flow } = await begin(query);
    expect(response.status).toBe(400);
    expect(await errorCodeOf(response)).toBe("bad_request");
    expect(location).toBeNull();
    expect(flow).toBe("");
  });
});

describe("retour de GitHub", () => {
  test("remet un code à l'application, sans ouvrir de session dans le navigateur", async () => {
    const browserSession = signInDirectly(env, db);
    db.run("DELETE FROM audit_events");
    const { response, address, code } = await obtainCode(browserSession);
    expect(response.status).toBe(303);
    expect(address.origin).toBe(`http://127.0.0.1:${PORT}`);
    expect(address.pathname).toBe("/signed-in");
    expect(address.searchParams.get("challenge")).toBe(CHALLENGE);
    expect(code).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(cookieHeader(response, "pipliner_session")).toBe("");
    expect(cookieHeader(response, "pipliner_oauth")).toContain("Max-Age=0");
    // La session que ce navigateur avait déjà sur le site reste la seule, et reste ouverte.
    expect(sessionCount()).toBe(1);
    expect(actions()).toEqual([]);
    expect((await app.request("/api/session", asSession(browserSession))).status).toBe(200);
  });

  test("refus sur GitHub, state différent, GitHub en panne : l'application reçoit la raison", async () => {
    githubAnswers();
    const reasonOf = async (query: (state: string) => string): Promise<string | null> => {
      const { flow, state } = await begin();
      const response = await comeBack(query(state), flow);
      const address = new URL(response.headers.get("location") ?? "", env.appOrigin);
      expect(response.status).toBe(303);
      expect(address.origin).toBe(`http://127.0.0.1:${PORT}`);
      expect(address.searchParams.get("challenge")).toBe(CHALLENGE);
      expect(address.searchParams.has("code")).toBe(false);
      return address.searchParams.get("error");
    };
    expect(await reasonOf((state) => `error=access_denied&state=${state}`)).toBe("denied");
    expect(await reasonOf(() => "code=code-123&state=state-forge")).toBe("expired");
    expect(github.callsTo("POST", TOKEN_PATH)).toHaveLength(0);
    githubAnswers({ access_token: "ghu_not-a-real-token", token_type: "bearer" });
    expect(await reasonOf((state) => `code=code-123&state=${state}`)).toBe("config");
    github.respond("POST", TOKEN_PATH, () => new Response("down", { status: 502 }));
    expect(await reasonOf((state) => `code=code-123&state=${state}`)).toBe("github");
    expect(sessionCount()).toBe(0);
  });

  test("sans cookie de flux, l'application est inconnue : page de connexion du site", async () => {
    githubAnswers();
    const response = await app.request("/auth/callback?code=code-123&state=peu-importe");
    expect(response.headers.get("location")).toBe("/login?error=expired");
  });
});

describe("échange du code contre la session", () => {
  test("le bon vérificateur ouvre la session, protégée par le code du jour", async () => {
    const { code } = await obtainCode();
    const response = await claim({ code, verifier: VERIFIER });
    expect(response.status).toBe(204);
    const header = cookieHeader(response, "pipliner_session");
    expect(header).toContain("HttpOnly");
    expect(header).toContain(`Max-Age=${30 * 86_400}`);
    expect(actions()).toEqual(["session.create"]);
    const cookie = cookieValue(response, "pipliner_session");
    const session = await app.request("/api/session", asSession(cookie));
    expect(((await session.json()) as SessionBody).secondFactor).toBe("setup");
    const orgs = await app.request("/api/orgs", asSession(cookie));
    expect(orgs.status).toBe(403);
    expect(await errorCodeOf(orgs)).toBe("second_factor_required");
  });

  test("un code ne sert qu'une fois", async () => {
    const { code } = await obtainCode();
    expect((await claim({ code, verifier: VERIFIER })).status).toBe(204);
    const again = await claim({ code, verifier: VERIFIER });
    expect(again.status).toBe(401);
    expect(await errorCodeOf(again)).toBe("unauthorized");
    expect(cookieHeader(again, "pipliner_session")).toBe("");
    expect(sessionCount()).toBe(1);
  });

  test("un mauvais vérificateur détruit le code et révoque le jeton GitHub", async () => {
    const { code } = await obtainCode();
    expect((await claim({ code, verifier: randomToken() })).status).toBe(401);
    expect(github.callsTo("DELETE", REVOKE_PATH)).toHaveLength(1);
    expect((await claim({ code, verifier: VERIFIER })).status).toBe(401);
    expect(sessionCount()).toBe(0);
  });

  test.each([
    ["code inconnu", { code: randomToken(), verifier: VERIFIER }, 401],
    ["code mal formé", { code: "court", verifier: VERIFIER }, 400],
    ["vérificateur absent", { code: randomToken() }, 400],
    ["corps vide", null, 400],
  ])("%s : refusé", async (_case, body, status) => {
    expect((await claim(body)).status).toBe(status);
    expect(sessionCount()).toBe(0);
  });

  test("sans en-tête Origin, ou avec un autre : refusé, et le code reste valable", async () => {
    // Un site étranger ne peut pas poser sa session dans un navigateur (connexion forcée).
    const { code } = await obtainCode();
    const wrongOrigins: Record<string, string>[] = [{}, { Origin: "https://evil.example" }];
    for (const headers of wrongOrigins) {
      const refused = await claim({ code, verifier: VERIFIER }, headers);
      expect(refused.status).toBe(403);
      expect(await errorCodeOf(refused)).toBe("forbidden_origin");
    }
    expect((await claim({ code, verifier: VERIFIER })).status).toBe(204);
  });

  test("l'ancienne session de l'application est fermée et son jeton révoqué", async () => {
    const first = await obtainCode();
    const old = cookieValue(await claim({ code: first.code, verifier: VERIFIER }), "pipliner_session");
    const second = await obtainCode();
    const response = await claim(
      { code: second.code, verifier: VERIFIER },
      { Origin: env.appOrigin, Cookie: `pipliner_session=${old}` },
    );
    expect(response.status).toBe(204);
    expect(sessionCount()).toBe(1);
    expect(github.callsTo("DELETE", REVOKE_PATH)).toHaveLength(1);
    expect((await app.request("/api/session", asSession(old))).status).toBe(401);
  });

  test("aucun jeton, code, défi, vérificateur ni login dans le journal", async () => {
    const { code } = await obtainCode();
    await claim({ code, verifier: VERIFIER });
    const journal = logged.join("");
    expect(journal).toContain("auth.signed_in");
    for (const secret of ["ghu_", "ghr_", code, VERIFIER, CHALLENGE, "octo-test"]) expect(journal).not.toContain(secret);
  });
});

describe("codes en attente (mémoire du serveur)", () => {
  const person = { viewer: FAKE_OWNER, tokens: FAKE_TOKENS };

  test("un code non réclamé expire, et son jeton GitHub est révoqué une seule fois", async () => {
    const revoked: string[] = [];
    const waiting = new DesktopSignIns(async (token) => void revoked.push(token), 20);
    const code = waiting.issue(CHALLENGE, person);
    await Bun.sleep(60);
    expect(revoked).toEqual([FAKE_TOKENS.accessToken]);
    expect(await waiting.claim(code, VERIFIER)).toBeNull();
    expect(revoked).toHaveLength(1);
  });

  test("un code réclamé à temps n'est pas révoqué ensuite", async () => {
    const revoked: string[] = [];
    const waiting = new DesktopSignIns(async (token) => void revoked.push(token), 20);
    expect(await waiting.claim(waiting.issue(CHALLENGE, person), VERIFIER)).toEqual(person);
    await Bun.sleep(60);
    expect(revoked).toEqual([]);
  });

  test("une révocation en panne à l'expiration est journalisée, sans son message", async () => {
    const waiting = new DesktopSignIns(() => Promise.reject(new TypeError("détail interne")), 10);
    waiting.issue(CHALLENGE, person);
    await Bun.sleep(40);
    expect(logged.join("")).toContain("auth.desktop_revoke_failed");
    expect(logged.join("")).not.toContain("détail interne");
  });
});
