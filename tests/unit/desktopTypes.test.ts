import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { DESKTOP_FILES, domainExamples, rustTypes } from "../../scripts/desktopTypes.ts";

/**
 * L'application de bureau est écrite en Rust : elle ne peut pas importer `domain/`. Ses types et les
 * exemples de ses règles en sont donc générés, et ces tests échouent dès qu'ils ne sont plus à jour.
 */
const HOW_TO_UPDATE = "Fichier généré périmé. Lancer : bun scripts/desktopTypes.ts";
const contract = (text: string) => new Map([["domain/sample.ts", text]]);

describe("fichiers générés de l'application de bureau", () => {
  test("les types Rust suivent les contrats de domain/", () => {
    expect(readFileSync(DESKTOP_FILES.types, "utf8") === rustTypes(), HOW_TO_UPDATE).toBe(true);
  });

  test("les exemples suivent les règles de domain/", () => {
    expect(readFileSync(DESKTOP_FILES.examples, "utf8") === domainExamples(), HOW_TO_UPDATE).toBe(true);
  });

  test("chaque issue d'un état d'exécution et d'un plan de lancement a son exemple", () => {
    const examples = JSON.parse(domainExamples());
    const labels = new Set(examples.signals.map((entry: { label: string }) => entry.label));
    for (const label of ["No runs", "In progress", "Waiting for approval", "Timed out", "Completed"]) {
      expect([...labels]).toContain(label);
    }
    const plans: Record<string, unknown[] | boolean>[] = examples.plans.map((entry: { plan: object }) => entry.plan);
    for (const list of ["items", "emptyRepos", "unchosenRepos", "unreadableRepos"]) {
      expect(plans.some((plan) => (plan[list] as unknown[]).length > 0), list).toBe(true);
    }
    expect(plans.some((plan) => plan.overLimit === true)).toBe(true);
  });
});

describe("générateur de types Rust", () => {
  test("traduit chaque forme des contrats", () => {
    const rust = rustTypes(
      contract(`
        export const RETURN_PATH = "/back";
        export const REASONS = ["denied", "timed_out"] as const;
        export type Reason = (typeof REASONS)[number];
        export type Level = "low" | "very_high";
        export interface Body {
          readonly ref: string;
          readonly runId: number | null;
          readonly active: boolean;
          readonly level: Level;
          readonly tags: readonly string[];
          readonly owner: { readonly avatarUrl: string };
          readonly note?: string;
        }
        export type Outcome =
          | { readonly status: "done"; readonly id: number }
          | { readonly status: "not_sent"; readonly why: "late" | "refused" };
        export type Answer = { readonly code: string } | { readonly recoveryCode: string };
      `),
      ["RETURN_PATH", "Reason", "Body", "Outcome", "Answer"],
    );
    const lines = rust.split("\n").map((line) => line.trim());
    for (const line of [
      'pub const RETURN_PATH: &str = "/back";',
      "pub enum Reason {",
      "TimedOut,",
      "pub struct Body {",
      "pub r#ref: String,",
      "pub run_id: Option<u64>,",
      "pub active: bool,",
      "pub level: Level,",
      "VeryHigh,",
      "pub tags: Vec<String>,",
      "pub owner: BodyOwner,",
      "pub avatar_url: String,",
      '#[serde(skip_serializing_if = "Option::is_none")]',
      "pub note: Option<String>,",
      '#[serde(tag = "status", rename_all = "snake_case")]',
      "NotSent(OutcomeNotSent),",
      "pub why: OutcomeNotSentWhy,",
      "#[serde(untagged)]",
      "RecoveryCode(AnswerRecoveryCode),",
      "#[serde(other)]",
      "Unrecognized,",
    ]) {
      expect(lines).toContain(line);
    }
    // Une forme n'est écrite qu'une fois, même employée à plusieurs endroits.
    expect(lines.filter((line) => line === "pub enum Level {")).toHaveLength(1);
  });

  test.each([
    ["intersection", "export type Body = { readonly a: string } & { readonly b: string };"],
    ["type mêlé", "export interface Body { readonly a: string | number }"],
    ["dictionnaire", "export interface Body { readonly a: Record<string, number> }"],
    ["fonction", "export interface Body { a(): string }"],
    ["héritage", "export interface Base { readonly a: string }\nexport interface Body extends Base { readonly b: string }"],
    ["type absent", "export interface Body { readonly a: Missing }"],
    ["nom que serde ne retrouverait pas", "export interface Body { readonly html_url: string }"],
    ["valeur que serde ne retrouverait pas", 'export interface Body { readonly a: "not-snake" }'],
  ])("%s : le générateur s'arrête, sans rien deviner", (_case, text) => {
    expect(() => rustTypes(contract(text), ["Body"])).toThrow("domain/sample.ts");
  });
});
