import { Hono, type Context } from "hono";
import { HttpError } from "../exceptions/HttpError.ts";
import { originGuard } from "../middleware/originGuard.ts";
import { DEFAULT_RETURN_TO, DesktopSessionBody, DesktopStartQuery } from "../schemas/api.schema.ts";
import { parseJsonBody } from "../validators/parseJsonBody.ts";
import { grantSession, redirectToGitHub, type AuthDeps } from "./auth.ts";

/**
 * Connexion de l'application de bureau (déroulement : `domain/desktopContract.ts`) :
 * `GET /auth/desktop/start`, ouvert dans le navigateur, puis `POST /auth/desktop/session`, appelé par
 * l'application. Entre les deux, `GET /auth/callback` est celui du site. La session obtenue est une
 * session ordinaire : le code à 6 chiffres du jour reste à saisir avant d'agir.
 */
export function desktopAuthRouter(deps: AuthDeps): Hono {
  return new Hono()
    .get("/start", (c) => startDesktopSignIn(c, deps))
    .post("/session", originGuard(deps.env.appOrigin), (c) => claimSession(c, deps));
}

function startDesktopSignIn(c: Context, deps: AuthDeps): Promise<Response> {
  const query = DesktopStartQuery.safeParse(c.req.query());
  if (!query.success) throw new HttpError(400, "bad_request", "Open the sign-in from the EasyActions app");
  return redirectToGitHub(c, deps, { returnTo: DEFAULT_RETURN_TO, desktop: query.data });
}

async function claimSession(c: Context, deps: AuthDeps): Promise<Response> {
  const { code, verifier } = await parseJsonBody(c, DesktopSessionBody);
  const person = await deps.desktop.claim(code, verifier);
  // ÉCHEC FERMÉ : une seule réponse pour un code inconnu, expiré, déjà servi ou volé.
  if (!person) throw new HttpError(401, "unauthorized", "This sign-in has expired");
  await grantSession(c, deps, person, "/auth/desktop/session");
  return c.body(null, 204);
}
