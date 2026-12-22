// [LSP-VERIFY-GENERIC] Every system contributes to the same code-first tree.
import type { VerifyHost } from "./host";
import type { VerificationObligation, VerificationWorkspaceReport } from "./wire-generated";

/**
 * View nodes retain the host's statements, including repeated occurrences. A statement's
 * origin is its system, and also its project when no parent row says which that is.
 */
export type ProofTreeNode =
  | { readonly kind: "project" | "method" | "unlinked"; readonly label: string; readonly children: ProofTreeNode[] }
  | { readonly kind: "obligation"; readonly obligation: VerificationObligation; readonly origin: string | undefined };

type Methods = Map<string, ProofTreeNode[]>;

function bucket<Value>(map: Map<string, Value>, key: string, create: () => Value): Value {
  const existing = map.get(key);
  if (existing !== undefined) {
    return existing;
  }
  const value = create();
  map.set(key, value);
  return value;
}

function target(
  projects: Map<string, Methods>,
  link: NonNullable<VerificationObligation["bridge"]>,
  projectOf: VerifyHost["projectOf"] | undefined,
): ProofTreeNode[] {
  const project = projectOf?.(link.source_file) ?? "Outside a project";
  const methods = bucket(projects, project, () => new Map<string, ProofTreeNode[]>());
  return bucket(methods, link.symbol_name, () => []);
}

function projectNode([label, methods]: [string, Methods]): ProofTreeNode {
  const children = Array.from(methods, ([name, rows]): ProofTreeNode => ({ kind: "method", label: name, children: rows }));
  children.sort((left, right) => nodeLabel(left).localeCompare(nodeLabel(right)));
  return { kind: "project", label, children };
}

/** Prefer a human description to a theorem identifier. */
export function nodeLabel(node: ProofTreeNode): string {
  if (node.kind !== "obligation") {
    return node.label;
  }
  const detail = node.obligation.detail?.trim() ?? "";
  return detail === "" ? node.obligation.name : detail;
}

/** Group once per report, using host metadata only. Unlinked models always come last. */
export function proofTree(
  report: VerificationWorkspaceReport | undefined,
  host?: Pick<VerifyHost, "projectOf" | "verifiers">,
): ProofTreeNode[] {
  const names = new Map(host?.verifiers.value.map((info) => [info.id, info.display_name]));
  const projects = new Map<string, Methods>();
  const loose: ProofTreeNode[] = [];
  for (const row of report?.files.flatMap((file) => file.obligations) ?? []) {
    const name = names.get(row.verifier_id);
    if (row.bridge === undefined) {
      const origin = [name, host?.projectOf(row.file_path)].filter(Boolean).join(" · ");
      loose.push({ kind: "obligation", obligation: row, origin });
    } else {
      target(projects, row.bridge, host?.projectOf).push({ kind: "obligation", obligation: row, origin: name });
    }
  }
  return rootNodes(projects, loose);
}

function rootNodes(projects: Map<string, Methods>, loose: ProofTreeNode[]): ProofTreeNode[] {
  const roots = Array.from(projects, projectNode);
  roots.sort((left, right) => nodeLabel(left).localeCompare(nodeLabel(right)));
  if (loose.length > 0) {
    roots.push({ kind: "unlinked", label: "Not linked to code", children: loose });
  }
  return roots;
}
