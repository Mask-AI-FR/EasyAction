import { Hono, type Context } from "hono";
import { deleteCookie, getCookie, setCookie } from "hono/cookie";
import type { LoginErrorCode } from "../../domain/apiContract.ts";
import { desktopReturnUrl, type DesktopTarget } from "../../domain/desktopContract.ts";
import { GitHubApiError } from "../adapters/githubApi.ts";
import { getViewer } from "../adapters/githubRepos.ts";
import { authorizeUrl, exchangeCode, GitHubOAuthError } from "../adapters/githubOAuth.ts";
import { codeChallengeOf, randomToken, sameSecret } from "../auth/pkce.ts";
import {
  FLOW_MAX_AGE_SECONDS,
  openOAuthFlow,
  sealOAuthFlow,
  type CookiePolicy,
  type OAuthFlow,
} from "../auth/sessionCookie.ts";
import type { PiplinerEnv } from "../config/env.ts";
import { errorFields, logger } from "../config/logger.ts";
import { originGuard } from "../middleware/originGuard.ts";
import { CallbackQuery, safeReturnTo } from "../schemas/api.schema.ts";
import { toFreshTokens, type GitHubTokens } from "../services/githubTokens.ts";
import type { DashboardCollector } from "../services/dashboardCollector.ts";
import type { DesktopSignIns, SignedInPerson } from "../services/desktopSignIn.ts";
import { endSessions, openSession, resolveSession, type SessionStore } from "../services/sessions.ts";
import type { EffectiveSettings } from "../services/settings.ts";
import type { TwoFactorStore } from "../services/twoFactor.ts";

/** Ce dont les routes d'authentification et d'API ont besoin, construit une fois par `buildApp`. */
export interface AuthDeps {
  readonly env: PiplinerEnv;
  /** Clé du cookie de flux de connexion (dérivée de `SESSION_SECRET`). */
  readonly key: Uint8Array;
  readonly cookies: CookiePolicy;
  readonly sessions: SessionStore;
  readonly tokens: GitHubTokens;
  readonly twoFactor: TwoFactorStore;
  /** Réglages du site en vigueur (connexion à GitHub, plafonds), relus à chaque appel. */
  readonly settings: () => EffectiveSettings;
  /** Tableau de bord : collecte et mémoire courte, effacée à la déconnexion et aux changements de réglages. */
  readonly dashboard: DashboardCollector;
  /** Connexions terminées dans le navigateur, que l'application de bureau n'a pas encore réclamées. */
  readonly desktop: DesktopSignIns;
}

/**
 * Connexion par GitHub App (flux « web application » avec `state` + PKCE S256) :
 * `GET /auth/login` → GitHub → `GET /auth/callback` → session en base + cookie → retour à la page
 * demandée. `POST /auth/logout` ferme la session et révoque le jeton. Les échecs renvoient vers
 * `/login?error=<code>` avec un code stable, jamais un message de GitHub.
 * Le retour sert aussi à l'application de bureau (`desktopAuth.ts`) : son navigateur reçoit alors un
 * code pour elle, ou la même raison d'échec, et aucun cookie de session.
 */
export function authRouter(deps: AuthDeps): Hono {
  return new Hono()
    .get("/login", (c) => redirectToGitHub(c, deps, { returnTo: safeReturnTo(c.req.query("returnTo")) }))
    .get("/callback", (c) => finishSignIn(c, deps))
    .post("/logout", originGuard(deps.env.appOrigin), (c) => signOut(c, deps));
}

function callbackUrl(env: PiplinerEnv): string {
  return `${env.appOrigin}/auth/callback`;
}

/** Attributs des cookies de Pipliner : HttpOnly, SameSite=Lax, Path=/, Secure en https. */
export function sessionCookieAttributes(deps: Pick<AuthDeps, "cookies">, maxAge: number) {
  return { httpOnly: true, secure: deps.cookies.secure, sameSite: "Lax", path: "/", maxAge } as const;
}

/** Commence une connexion, pour le site ou pour l'application de bureau (`destination.desktop`). */
export async function redirectToGitHub(
  c: Context,
  deps: AuthDeps,
  destination: Pick<OAuthFlow, "returnTo" | "desktop">,
): Promise<Response> {
  const state = randomToken();
  const codeVerifier = randomToken();
  const sealed = await sealOAuthFlow({ state, codeVerifier, ...destination }, deps.key);
  setCookie(c, deps.cookies.flowName, sealed, sessionCookieAttributes(deps, FLOW_MAX_AGE_SECONDS));
  const target = authorizeUrl(deps.settings().github, {
    state,
    codeChallenge: codeChallengeOf(codeVerifier),
    redirectUri: callbackUrl(deps.env),
  });
  return c.redirect(destination.desktop ? withAccountChoice(target) : target, 302);
}

/**
 * Fait toujours afficher le choix du compte par GitHub. Sans lui, une personne qui a déjà autorisé
 * l'app est renvoyée sans rien voir : un simple lien, ouvert par un autre programme de cet ordinateur,
 * suffirait à lui remettre un code. Le site n'en a pas besoin : il ne remet rien à un programme.
 */
function withAccountChoice(target: string): string {
  const address = new URL(target);
  address.searchParams.set("prompt", "select_account");
  return address.href;
}

async function finishSignIn(c: Context, deps: AuthDeps): Promise<Response> {
  const flow = await openOAuthFlow(getCookie(c, deps.cookies.flowName), deps.key);
  deleteCookie(c, deps.cookies.flowName, { path: "/", secure: deps.cookies.secure });
  const query = CallbackQuery.safeParse(c.req.query());
  // ÉCHEC FERMÉ (anti-falsification) : sans flux valide, sans code ou avec un `state` différent,
  // aucun échange n'est tenté.
  if (!flow || !query.success) return backToSignIn(c, "expired", flow?.desktop);
  if (query.data.error) {
    return backToSignIn(c, query.data.error === "access_denied" ? "denied" : "github", flow.desktop);
  }
  const { code, state } = query.data;
  if (!code || !state || !sameSecret(state, flow.state)) return backToSignIn(c, "expired", flow.desktop);
  try {
    return await completeSignIn(c, deps, flow, code);
  } catch (err) {
    if (!(err instanceof GitHubOAuthError || err instanceof GitHubApiError)) throw err;
    // ÉCHEC FERMÉ : GitHub n'a pas abouti, aucun cookie de session n'est posé.
    logger.warn("auth.sign_in_failed", {
      route: "/auth/callback",
      upstream: "github",
      ...errorFields(err),
    });
    return backToSignIn(c, "github", flow.desktop);
  }
}

/** Pour le site : la session et la page demandée. Pour l'application de bureau : un code, sans session. */
async function completeSignIn(c: Context, deps: AuthDeps, flow: OAuthFlow, code: string): Promise<Response> {
  const person = await identify(deps, flow.codeVerifier, code);
  if (!person) return backToSignIn(c, "config", flow.desktop);
  if (flow.desktop) {
    const claimCode = deps.desktop.issue(flow.desktop.challenge, person);
    return c.redirect(desktopReturnUrl(flow.desktop, { code: claimCode }), 303);
  }
  await grantSession(c, deps, person, "/auth/callback");
  return c.redirect(flow.returnTo, 303);
}

/** La personne et ses jetons ; `null` si GitHub a rendu un jeton sans fin, alors révoqué aussitôt. */
async function identify(deps: AuthDeps, codeVerifier: string, code: string): Promise<SignedInPerson | null> {
  const { github } = deps.settings();
  const granted = await exchangeCode(github, { code, codeVerifier, redirectUri: callbackUrl(deps.env) });
  const tokens = toFreshTokens(granted);
  if (!tokens) {
    // ÉCHEC FERMÉ : l'app GitHub doit expirer ses jetons utilisateur (8 h, avec un jeton de
    // rafraîchissement) ; un jeton sans fin n'est ni conservé ni laissé actif.
    logger.warn("auth.token_without_expiry", { route: "/auth/callback", upstream: "github" });
    await deps.tokens.revokeQuietly(granted.accessToken, "/auth/callback");
    return null;
  }
  const viewer = await getViewer(github, tokens.accessToken).catch(async (err: unknown) => {
    await deps.tokens.revokeQuietly(tokens.accessToken, "/auth/callback");
    throw err;
  });
  return { viewer, tokens };
}

/** Ouvre la session, pose son cookie, et ferme celle que cet appelant avait déjà. */
export async function grantSession(
  c: Context,
  deps: AuthDeps,
  { viewer, tokens }: SignedInPerson,
  route: string,
): Promise<void> {
  const opened = openSession(deps.sessions, viewer, tokens, getCookie(c, deps.cookies.sessionName));
  await deps.tokens.revokeEnded(opened.ended, route);
  setCookie(c, deps.cookies.sessionName, opened.cookieValue, sessionCookieAttributes(deps, opened.maxAgeSeconds));
  logger.info("auth.signed_in", { route });
}

/** Ferme la session de ce navigateur (s'il en a une), puis révoque son jeton GitHub (échec ouvert). */
async function signOut(c: Context, deps: AuthDeps): Promise<Response> {
  const cookie = getCookie(c, deps.cookies.sessionName);
  deleteCookie(c, deps.cookies.sessionName, { path: "/", secure: deps.cookies.secure });
  const session = cookie ? resolveSession(deps.sessions, cookie) : null;
  if (session) {
    const ended = endSessions(
      deps.sessions,
      { idHash: session.idHash },
      { action: "session.end", actorId: session.userId },
    );
    deps.dashboard.forgetUser(session.userId);
    await deps.tokens.revokeEnded(ended, "/auth/logout");
  }
  return c.body(null, 204);
}

/** Vers la page de connexion du site, ou vers l'application de bureau si la demande venait d'elle. */
function backToSignIn(c: Context, reason: LoginErrorCode, desktop?: DesktopTarget): Response {
  return c.redirect(desktop ? desktopReturnUrl(desktop, { error: reason }) : `/login?error=${reason}`, 303);
}
