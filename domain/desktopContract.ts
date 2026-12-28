import type { LoginErrorCode } from "./apiContract.ts";

/**
 * Connexion de l'application de bureau (`desktop/`), qui ne voit jamais le mot de passe GitHub ni les
 * cookies du navigateur :
 * 1. l'application écoute sur un port libre de CET ordinateur, tire un secret (le « vérificateur ») et
 *    ouvre `/auth/desktop/start` dans le navigateur, avec le port et le SHA-256 du secret (le « défi ») ;
 * 2. la connexion GitHub se passe dans le navigateur, comme pour le site, sans y ouvrir de session ;
 * 3. le navigateur est renvoyé vers l'application avec un code valable une fois, 60 secondes ;
 * 4. `POST /auth/desktop/session` échange ce code contre la session, si le vérificateur est le bon.
 */

/** Où l'application attend la fin de la connexion, sur son adresse `http://127.0.0.1:<port>`. */
export const DESKTOP_RETURN_PATH = "/signed-in";

/** L'application qui attend : son port, et le défi que seul son vérificateur ouvre. */
export interface DesktopTarget {
  readonly port: number;
  /** base64url(SHA-256(vérificateur)), 43 caractères. */
  readonly challenge: string;
}

/** Corps de `POST /auth/desktop/session` ; la réponse (204) ne porte que le cookie de session. */
export interface DesktopSessionRequest {
  readonly code: string;
  readonly verifier: string;
}

/**
 * Adresse où le navigateur quitte le site. L'hôte est toujours la boucle locale, jamais une valeur
 * reçue : cette adresse ne peut mener nulle part ailleurs. Le défi permet à l'application de
 * reconnaître SA connexion et d'ignorer tout autre appel.
 */
export function desktopReturnUrl(
  target: DesktopTarget,
  result: { readonly code: string } | { readonly error: LoginErrorCode },
): string {
  const address = new URL(DESKTOP_RETURN_PATH, `http://127.0.0.1:${target.port}`);
  address.search = new URLSearchParams({ challenge: target.challenge, ...result }).toString();
  return address.href;
}
