import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import ts from "typescript";
import { defaultOrgOf } from "../domain/defaultOrg.ts";
import { planDispatch } from "../domain/dispatchPlan.ts";
import type { RepoSummary, RunConclusion, RunStatus, WorkflowState, WorkflowSummary } from "../domain/githubTypes.ts";
import { keepTracking, nextPollSeconds } from "../domain/pollingPolicy.ts";
import { DEFAULT_REPO_QUERY, languagesOf, queryRepos } from "../domain/repoQuery.ts";
import { isFinished, runSignalOf } from "../domain/runStatus.ts";
import { Selection } from "../domain/selection.ts";

/**
 * Ce que l'application de bureau (`desktop/`, en Rust) reprend de `domain/`, qui en reste le seul
 * propriétaire : `bun scripts/desktopTypes.ts` écrit les types Rust des contrats HTTP et les exemples
 * des règles partagées. `tests/unit/desktopTypes.test.ts` échoue dès qu'un des deux est périmé.
 *
 * Le générateur ne connaît que les formes employées par ces contrats. ÉCHEC FERMÉ : toute autre forme
 * l'arrête avec son emplacement, plutôt que de donner un type Rust approximatif.
 */
const ROOT = join(import.meta.dir, "..");

export const DESKTOP_FILES = {
  types: join(ROOT, "desktop/src/server_types.rs"),
  examples: join(ROOT, "desktop/tests/domain_examples.json"),
} as const;

/** Ce que l'application lit ou envoie ; les formes qu'ils emploient suivent d'elles-mêmes. */
const WANTED: readonly string[] = [
  "ApiErrorBody",
  "SessionBody",
  "OrgsBody",
  "ReposBody",
  "BranchesBody",
  "WorkflowsBody",
  "LoginErrorCode",
  "DispatchRequestBody",
  "DispatchBody",
  "RunsBody",
  "VerifyRequest",
  "DesktopSessionRequest",
  "DESKTOP_RETURN_PATH",
];

const HEADER = `// Fichier généré par \`bun scripts/desktopTypes.ts\` à partir de \`domain/*.ts\`, seul propriétaire de ces
// formes : ne pas le modifier à la main. \`tests/unit/desktopTypes.test.ts\` échoue s'il est périmé.
// Plus de dix types publics, par exception : il suit le contrat du serveur, forme pour forme.

use serde::{Deserialize, Serialize};
`;

const DERIVES = "#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]";
const COPY_DERIVES = "#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]";
/** Sans elle, une valeur ajoutée au serveur rendrait illisible toute la réponse qui la contient. */
const UNRECOGNIZED = [
  "    /// Une valeur plus récente que cette version de l'application.",
  "    #[serde(other)]",
  "    Unrecognized,",
];
const RUST_KEYWORDS = new Set(["as", "const", "enum", "fn", "impl", "in", "loop", "match", "mod", "move", "ref", "static", "struct", "trait", "type", "use", "where"]);
const PRIMITIVES = new Map<ts.SyntaxKind, string>([
  [ts.SyntaxKind.StringKeyword, "String"],
  // Identifiants, compteurs et durées : jamais négatifs ni décimaux dans ces contrats.
  [ts.SyntaxKind.NumberKeyword, "u64"],
  [ts.SyntaxKind.BooleanKeyword, "bool"],
]);

type Declaration = ts.InterfaceDeclaration | ts.TypeAliasDeclaration | ts.VariableDeclaration;

export function rustTypes(
  contracts: ReadonlyMap<string, string> = readContracts(),
  wanted: readonly string[] = WANTED,
): string {
  const writer = new RustWriter(declarationsOf(contracts));
  for (const name of wanted) writer.declared(name);
  return `${HEADER}\n${writer.text()}\n`;
}

/** Un exemple par ligne : une règle qui change se lit dans la différence. */
export function domainExamples(): string {
  const examples = {
    signals: signalExamples(),
    polling: pollingExamples(),
    tracking: trackingExamples(),
    plans: planExamples(),
    repos: SAMPLE_REPOS,
    languages: languagesOf(SAMPLE_REPOS),
    queries: queryExamples(),
    defaultOrgs: defaultOrgExamples(),
  };
  const groups = Object.entries(examples).map(([name, entries]) => {
    const lines = entries.map((entry) => `    ${JSON.stringify(entry)}`);
    return `  ${JSON.stringify(name)}: [\n${lines.join(",\n")}\n  ]`;
  });
  return `{\n${groups.join(",\n")}\n}\n`;
}

function readContracts(): Map<string, string> {
  const files = readdirSync(join(ROOT, "domain")).filter((name) => name.endsWith(".ts")).sort();
  return new Map(files.map((name) => [`domain/${name}`, readFileSync(join(ROOT, "domain", name), "utf8")]));
}

function declarationsOf(contracts: ReadonlyMap<string, string>): Map<string, Declaration> {
  const found = new Map<string, Declaration>();
  for (const [file, text] of contracts) {
    const source = ts.createSourceFile(file, text, ts.ScriptTarget.ESNext, true);
    for (const statement of source.statements) {
      if (ts.isInterfaceDeclaration(statement) || ts.isTypeAliasDeclaration(statement)) {
        found.set(statement.name.text, statement);
      }
      if (ts.isVariableStatement(statement)) {
        for (const variable of statement.declarationList.declarations) found.set(variable.name.getText(), variable);
      }
    }
  }
  return found;
}

function refuse(node: ts.Node, why: string): never {
  const source = node.getSourceFile();
  const line = source.getLineAndCharacterOfPosition(node.getStart()).line + 1;
  throw new Error(`${source.fileName}:${line} : ${why} : ${node.getText()}`);
}

/** Écrit chaque forme une seule fois : d'abord elle-même, puis celles qu'elle emploie. */
class RustWriter {
  private readonly blocks: string[] = [];
  private readonly names = new Set<string>();

  constructor(private readonly declarations: ReadonlyMap<string, Declaration>) {}

  text(): string {
    return this.blocks.join("\n\n");
  }

  /** Écrit une déclaration de `domain/` et rend son nom. `usedBy` : la forme qui l'emploie. */
  declared(name: string, usedBy?: ts.Node): string {
    if (this.names.has(name)) return name;
    const found = this.declarations.get(name);
    if (!found) throw new Error(`${usedBy?.getSourceFile().fileName ?? "WANTED"} : ${name} est absent de domain/`);
    if (ts.isVariableDeclaration(found)) return this.constant(name, found);
    if (ts.isInterfaceDeclaration(found)) {
      if (found.heritageClauses) return refuse(found, "héritage non géré");
      return this.struct(name, found, found.members);
    }
    return this.alias(name, found.type);
  }

  private constant(name: string, declaration: ts.VariableDeclaration): string {
    const value = declaration.initializer;
    if (!value || !ts.isStringLiteral(value)) return refuse(declaration, "seul un texte peut être une constante");
    return this.block(name, declaration, () => `pub const ${name}: &str = ${JSON.stringify(value.text)};`);
  }

  private alias(name: string, type: ts.TypeNode): string {
    const values = this.textsOf(type);
    if (values) return this.textEnum(name, type, values);
    if (ts.isUnionTypeNode(type) && type.types.every(ts.isTypeLiteralNode)) return this.union(name, type, type.types);
    return refuse(type, "forme non gérée");
  }

  /** Type Rust d'un champ ; `name` : le nom d'une forme écrite sur place. */
  private typeOf(type: ts.TypeNode, name: string): string {
    const primitive = PRIMITIVES.get(type.kind);
    if (primitive) return primitive;
    if (ts.isTypeOperatorNode(type) && type.operator === ts.SyntaxKind.ReadonlyKeyword) return this.typeOf(type.type, name);
    if (ts.isArrayTypeNode(type)) return `Vec<${this.typeOf(type.elementType, name)}>`;
    if (ts.isTypeLiteralNode(type)) return this.struct(name, type, type.members);
    if (ts.isTypeReferenceNode(type) && !type.typeArguments) return this.declared(type.typeName.getText(), type);
    const values = this.textsOf(type);
    if (values) return this.textEnum(name, type, values);
    return this.optional(type, name);
  }

  /** `T | null` : la seule union mêlée des contrats. */
  private optional(type: ts.TypeNode, name: string): string {
    const parts = ts.isUnionTypeNode(type) ? type.types : [];
    const [only, ...others] = parts.filter((part) => !isNull(part));
    if (!only || others.length > 0 || parts.length !== 2) return refuse(type, "forme non gérée");
    return `Option<${this.typeOf(only, name)}>`;
  }

  /** Les textes possibles de `"a" | "b"` ou de `(typeof LISTE)[number]` ; `null` pour toute autre forme. */
  private textsOf(type: ts.TypeNode): string[] | null {
    if (ts.isLiteralTypeNode(type)) return ts.isStringLiteral(type.literal) ? [type.literal.text] : null;
    if (ts.isUnionTypeNode(type)) {
      const texts = type.types.map((part) => (ts.isLiteralTypeNode(part) ? this.textsOf(part) : null));
      return texts.every((text) => text !== null) ? texts.flat() : null;
    }
    if (!ts.isIndexedAccessTypeNode(type)) return null;
    const list = this.declarations.get(/^\(typeof (\w+)\)\[number\]$/.exec(type.getText())?.[1] ?? "");
    const value = list && ts.isVariableDeclaration(list) ? list.initializer : undefined;
    if (!value || !ts.isAsExpression(value) || !ts.isArrayLiteralExpression(value.expression)) return null;
    return value.expression.elements.map((element) => (ts.isStringLiteral(element) ? element.text : refuse(element, "texte attendu")));
  }

  private textEnum(name: string, node: ts.Node, values: readonly string[]): string {
    return this.block(name, node, () => {
      const variants = values.map((value) => `    ${variantOf(value, node)},`);
      return [COPY_DERIVES, '#[serde(rename_all = "snake_case")]', `pub enum ${name} {`, ...variants, ...UNRECOGNIZED, "}"].join("\n");
    });
  }

  /** Une union d'objets : reconnue à leur champ commun à valeur fixe (`status`), ou à leurs seuls champs. */
  private union(name: string, node: ts.Node, parts: readonly ts.TypeLiteralNode[]): string {
    const tag = fieldsOf(parts[0]?.members ?? []).find((field) => parts.every((part) => fixedText(part, field.name)))?.name;
    return this.block(name, node, () => {
      const variants = parts.map((part) => {
        const first = fieldsOf(part.members)[0]?.name ?? "";
        const variant = tag ? variantOf(fixedText(part, tag) ?? "", part) : pascal(first);
        return `    ${variant}(${this.struct(`${name}${variant}`, part, part.members, tag)}),`;
      });
      const kind = tag ? `#[serde(tag = "${tag}", rename_all = "snake_case")]` : "#[serde(untagged)]";
      return [DERIVES, kind, `pub enum ${name} {`, ...variants, ...(tag ? UNRECOGNIZED : []), "}"].join("\n");
    });
  }

  private struct(name: string, node: ts.Node, members: Iterable<ts.TypeElement>, tag?: string): string {
    return this.block(name, node, () => {
      const lines = fieldsOf(members)
        .filter((field) => field.name !== tag)
        .flatMap((field) => {
          const type = this.typeOf(field.type, `${name}${pascal(field.name)}`);
          if (!field.optional) return [`    pub ${rustField(field.name, field.type)}: ${type},`];
          const omitted = '    #[serde(skip_serializing_if = "Option::is_none")]';
          return [omitted, `    pub ${rustField(field.name, field.type)}: Option<${type}>,`];
        });
      return [DERIVES, '#[serde(rename_all = "camelCase")]', `pub struct ${name} {`, ...lines, "}"].join("\n");
    });
  }

  /** Réserve la place du bloc avant d'écrire ce qu'il emploie : la lecture va du général au détail. */
  private block(name: string, node: ts.Node, write: () => string): string {
    if (this.names.has(name)) return refuse(node, `deux formes s'appelleraient ${name}`);
    this.names.add(name);
    const place = this.blocks.push("") - 1;
    const owner = this.declarations.has(name) ? `/// \`${node.getSourceFile().fileName}\`\n` : "";
    this.blocks[place] = `${owner}${write()}`;
    return name;
  }
}

interface Field {
  readonly name: string;
  readonly type: ts.TypeNode;
  readonly optional: boolean;
}

function fieldsOf(members: Iterable<ts.TypeElement>): Field[] {
  return [...members].map((member) => {
    if (!ts.isPropertySignature(member) || !member.type) return refuse(member, "seuls des champs typés sont gérés");
    return { name: member.name.getText(), type: member.type, optional: member.questionToken !== undefined };
  });
}

/** La valeur fixe d'un champ (`status: "rejected"`), ou `null`. */
function fixedText(part: ts.TypeLiteralNode, name: string): string | null {
  const type = fieldsOf(part.members).find((field) => field.name === name)?.type;
  return type && ts.isLiteralTypeNode(type) && ts.isStringLiteral(type.literal) ? type.literal.text : null;
}

function isNull(type: ts.TypeNode): boolean {
  return ts.isLiteralTypeNode(type) && type.literal.kind === ts.SyntaxKind.NullKeyword;
}

const pascal = (name: string): string => name.charAt(0).toUpperCase() + name.slice(1);

/** `htmlUrl` → `html_url`, que `rename_all = "camelCase"` ramène au nom d'origine. */
function rustField(name: string, node: ts.Node): string {
  if (!/^[a-z][A-Za-z0-9]*$/.test(name)) return refuse(node, `serde ne retrouverait pas le nom ${name}`);
  const snake = name.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`);
  return RUST_KEYWORDS.has(snake) ? `r#${snake}` : snake;
}

/** `timed_out` → `TimedOut`, que `rename_all = "snake_case"` ramène à la valeur d'origine. */
function variantOf(value: string, node: ts.Node): string {
  if (!/^[a-z][a-z0-9]*(?:_[a-z][a-z0-9]*)*$/.test(value)) return refuse(node, `serde ne retrouverait pas la valeur ${value}`);
  return value.split("_").map(pascal).join("");
}

/* Exemples : les entrées sont écrites ici, les résultats sont calculés par les règles de `domain/`. */

/** `satisfies` : une valeur ajoutée au contrat et oubliée ici ne compile pas. */
const STATUSES = Object.keys({
  queued: 1, in_progress: 1, completed: 1, waiting: 1, requested: 1, pending: 1,
} satisfies Record<RunStatus, 1>) as RunStatus[];
const CONCLUSIONS = Object.keys({
  success: 1, failure: 1, cancelled: 1, skipped: 1, timed_out: 1, action_required: 1, neutral: 1, stale: 1, startup_failure: 1,
} satisfies Record<RunConclusion, 1>) as RunConclusion[];

function signalExamples(): object[] {
  const runs = STATUSES.flatMap((status) => [null, ...CONCLUSIONS].map((conclusion) => ({ status, conclusion })));
  return [null, ...runs].map((run) => ({ ...run, ...runSignalOf(run), finished: run !== null && isFinished(run) }));
}

function pollingExamples(): object[] {
  const cases = [5, 8].flatMap((minSeconds) => [0, 1, 3, 4, 7, 30].map((repos) => ({ minSeconds, repos })));
  return cases.flatMap(({ minSeconds, repos }) =>
    [0, 1, 2, 5].map((failures) => ({ minSeconds, repos, failures, seconds: nextPollSeconds(minSeconds, repos, failures) })),
  );
}

function trackingExamples(): object[] {
  const usual = { startedAt: 1_000, now: 61_000, maxMinutes: 30, unfinished: 2, consecutiveFailures: 0 };
  const limit = usual.startedAt + usual.maxMinutes * 60_000;
  const changes = [{}, { unfinished: 0 }, { consecutiveFailures: 2 }, { consecutiveFailures: 3 }, { now: limit - 1 }, { now: limit }];
  return changes.map((change) => ({ ...usual, ...change })).map((state) => ({ ...state, keep: keepTracking(state) }));
}

const workflow = (id: number, state: WorkflowState = "active"): WorkflowSummary => ({
  id,
  name: `Pipeline ${id}`,
  path: `.github/workflows/pipeline-${id}.yml`,
  state,
  htmlUrl: `https://github.example/workflows/${id}`,
  latestRun: null,
});

/** Un dépôt coché : sa branche (`main` est la branche par défaut), ses pipelines lus, celui retenu. */
interface TickedSample {
  readonly name: string;
  readonly branch: string;
  readonly workflows: readonly WorkflowSummary[] | null;
  readonly remembered: number | null;
}

const ticked = (
  name: string,
  workflows: readonly WorkflowSummary[] | null,
  remembered: number | null = null,
  branch = "main",
): TickedSample => ({ name, branch, workflows, remembered });

const SAMPLE_PLANS: readonly { readonly maxTargets: number; readonly ticked: readonly TickedSample[] }[] = [
  { maxTargets: 20, ticked: [] },
  { maxTargets: 20, ticked: [ticked("one-active", [workflow(1), workflow(2, "disabled_manually")])] },
  { maxTargets: 20, ticked: [ticked("several", [workflow(1), workflow(2)]), ticked("picked", [workflow(3), workflow(4)], 4)] },
  { maxTargets: 20, ticked: [ticked("picked-then-disabled", [workflow(1), workflow(2), workflow(3, "disabled_inactivity")], 3)] },
  { maxTargets: 20, ticked: [ticked("picked-then-deleted", [workflow(1), workflow(2, "deleted")], 2)] },
  { maxTargets: 20, ticked: [ticked("none", []), ticked("all-disabled", [workflow(1, "disabled_fork")]), ticked("unread", null, 7)] },
  { maxTargets: 20, ticked: [ticked("z-first", [workflow(1)], null, "feature/été#1"), ticked("a-second", [workflow(2)])] },
  { maxTargets: 2, ticked: [ticked("a", [workflow(1)]), ticked("b", [workflow(2)])] },
  { maxTargets: 1, ticked: [ticked("a", [workflow(1)]), ticked("b", [workflow(2)])] },
];

function planExamples(): object[] {
  return SAMPLE_PLANS.map((sample) => {
    const repoOf = (name: string) => ({ owner: "octo-org", name, defaultBranch: "main" });
    const selection = sample.ticked.reduce((all, { name, branch }) => all.toggleRepo(repoOf(name), branch), Selection.empty);
    const found = (name: string) => sample.ticked.find((entry) => entry.name === name);
    const plan = planDispatch(selection, ({ name }) => found(name)?.workflows ?? null, ({ name }) => found(name)?.remembered ?? null, sample.maxTargets);
    return { ...sample, owner: "octo-org", defaultBranch: "main", plan };
  });
}

/** Noms choisis pour leur ordre : signes, chiffres et casse. Les deux « twin » ont le même dernier push. */
const SAMPLE_REPOS: readonly RepoSummary[] = [
  sampleRepo(1, "zebra", "2026-12-20T08:00:00Z", { language: "TypeScript", description: "The Payments front end" }),
  sampleRepo(2, "Alpha", "2026-12-26T09:30:00Z", { visibility: "public", language: "Rust" }),
  sampleRepo(3, "alpha-2", null, { language: "C++" }),
  sampleRepo(4, "alpha_2", "2025-01-02T00:00:00Z", { language: "C#", visibility: "internal" }),
  sampleRepo(5, "alpha.2", "2026-12-26T09:30:01Z", { language: "CSS", description: "Écrans de démonstration" }),
  sampleRepo(6, "alpha10", "2024-06-01T12:00:00Z", { archived: true, language: "TypeScript" }),
  sampleRepo(7, "twin-b", "2026-11-11T11:11:11Z", { language: "C" }),
  sampleRepo(8, "Twin-A", "2026-11-11T11:11:11Z", { visibility: "public" }),
  sampleRepo(9, "2fast", null, { archived: true, description: "alpha of nothing" }),
];

function sampleRepo(id: number, name: string, pushedAt: string | null, more: Partial<RepoSummary>): RepoSummary {
  const htmlUrl = `https://github.example/octo-org/${name}`;
  const rest = { description: null, visibility: "private", archived: false, language: null, defaultBranch: "main" } as const;
  return { id, owner: "octo-org", name, fullName: `octo-org/${name}`, ...rest, pushedAt, htmlUrl, ...more };
}

function queryExamples(): object[] {
  const changes = [
    {}, { sort: "name" }, { showArchived: true }, { showArchived: true, sort: "name" }, { search: "ALPHA" }, { search: "  payments " },
    { search: "écrans" }, { search: "nothing", showArchived: true }, { search: "absent" }, { visibility: "public" }, { visibility: "internal" },
    { language: "TypeScript" }, { language: "typescript" }, { search: "alpha", visibility: "private", language: "CSS", sort: "name" },
  ] as const;
  return changes.map((change) => {
    const { page: _page, ...query } = { ...DEFAULT_REPO_QUERY, ...change };
    return { ...query, names: queryRepos(SAMPLE_REPOS, { ...query, page: 1 }).matching.map((repo) => repo.name) };
  });
}

function defaultOrgExamples(): object[] {
  const cases: [string[], string | null][] = [
    [[], null], [[], "gone"], [["first", "Second"], null], [["first", "Second"], "second"], [["first", "Second"], "gone"], [["first", "Second"], ""],
  ];
  return cases.map(([logins, remembered]) => ({ logins, remembered, opened: defaultOrgOf(logins, remembered) }));
}

if (import.meta.main) {
  writeFileSync(DESKTOP_FILES.types, rustTypes());
  writeFileSync(DESKTOP_FILES.examples, domainExamples());
  process.stdout.write("desktop/src/server_types.rs et desktop/tests/domain_examples.json sont à jour\n");
}
