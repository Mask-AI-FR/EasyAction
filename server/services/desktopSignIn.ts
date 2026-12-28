import { createHash } from "node:crypto";
import type { GitHubViewer } from "../adapters/githubRepos.ts";
import { codeChallengeOf, randomToken, sameSecret } from "../auth/pkce.ts";
import { errorFields, logger } from "../config/logger.ts";
import type { FreshTokens } from "./sessions.ts";

/** Une personne que GitHub vient de reconnaître : de quoi ouvrir sa session. */
export interface SignedInPerson {
  readonly viewer: GitHubViewer;
  readonly tokens: FreshTokens;
}

interface Ticket {
  readonly challenge: string;
  readonly person: SignedInPerson;
  readonly expiry: ReturnType<typeof setTimeout>;
}

/** Le temps, pour le navigateur, de rejoindre l'application : une seconde d'ordinaire. */
const LIFETIME_MS = 60_000;

/**
 * Connexions que l'application de bureau n'a pas encore réclamées : un code à usage unique par
 * connexion, en mémoire seulement (un seul processus Bun sert EasyActions), sous le SHA-256 du code.
 *
 * ÉCHEC FERMÉ : un code inconnu, déjà servi, expiré, ou présenté avec un autre vérificateur n'ouvre
 * rien. Un jeton GitHub qui n'ouvrira pas de session est révoqué au lieu de rester actif ; seul un
 * arrêt du serveur pendant ces 60 secondes l'oublie, et il s'éteint alors de lui-même (8 h au plus).
 */
export class DesktopSignIns {
  private readonly tickets = new Map<string, Ticket>();

  constructor(
    private readonly revoke: (accessToken: string) => Promise<void>,
    private readonly lifetimeMs: number = LIFETIME_MS,
  ) {}

  /** Garde la personne et rend le code que le navigateur portera à l'application. */
  issue(challenge: string, person: SignedInPerson): string {
    const code = randomToken();
    const key = keyOf(code);
    const expiry = setTimeout(() => void this.expire(key), this.lifetimeMs);
    // L'attente d'un code ne doit pas retenir l'arrêt du serveur.
    expiry.unref();
    this.tickets.set(key, { challenge, person, expiry });
    return code;
  }

  /** La personne du code, une seule fois : le code est retiré AVANT que le vérificateur soit comparé. */
  async claim(code: string, verifier: string): Promise<SignedInPerson | null> {
    const ticket = this.take(keyOf(code));
    if (!ticket) return null;
    if (sameSecret(codeChallengeOf(verifier), ticket.challenge)) return ticket.person;
    await this.revoke(ticket.person.tokens.accessToken);
    return null;
  }

  private take(key: string): Ticket | null {
    const ticket = this.tickets.get(key);
    if (!ticket) return null;
    clearTimeout(ticket.expiry);
    this.tickets.delete(key);
    return ticket;
  }

  private async expire(key: string): Promise<void> {
    const ticket = this.take(key);
    if (!ticket) return;
    try {
      await this.revoke(ticket.person.tokens.accessToken);
    } catch (err) {
      // ÉCHEC OUVERT : aucune requête n'attend cette révocation, et une promesse rejetée arrêterait le
      // serveur pour tout le monde. Le code ne sert déjà plus, et le jeton GitHub expire de lui-même.
      logger.warn("auth.desktop_revoke_failed", errorFields(err));
    }
  }
}

function keyOf(code: string): string {
  return createHash("sha256").update(code).digest("base64url");
}
