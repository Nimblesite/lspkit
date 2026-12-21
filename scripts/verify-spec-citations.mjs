// Every `[LSP-VERIFY-…]` citation in the verify module's code, proofs, models, and docs
// must resolve to exactly one heading in docs/specs/LSP-VERIFY-SPEC.md.
// Implements the spec-citation gate of [LSP-VERIFY-TESTING].
//
//   node scripts/verify-spec-citations.mjs   (exit 1 on any undefined or duplicate ID)
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SKIP = new Set(["node_modules", "out", "bin", "obj", "target", ".vscode-test", "dist", ".lake"]);
const SOURCE_EXT = new Set([".rs", ".ts", ".mts", ".mjs", ".lean", ".md", ".toml", ".td", ".json"]);

function* walk(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (SKIP.has(entry.name)) continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) yield* walk(full);
    else if (SOURCE_EXT.has(path.extname(entry.name)) || entry.name === "Makefile") yield full;
  }
}

const headings = new Map();
for (const file of walk(path.join(root, "docs", "specs"))) {
  for (const match of fs.readFileSync(file, "utf8").matchAll(/^#+ \[([A-Z][A-Z0-9-]+)\]/gm)) {
    headings.set(match[1], (headings.get(match[1]) ?? 0) + 1);
  }
}
const duplicates = [...headings].filter(([, count]) => count > 1).map(([id]) => id);

const CITATION = /\[(LSP-VERIFY(?:-[A-Z0-9]+)*)\]/g;

const VERIFY_PATHS = [
  "crates/lspkit-server/src/verify.rs",
  "crates/lspkit-server/src/verify",
  "crates/lspkit-server/tests",
  "packages/lsp-profiler-ui/src/verify",
  "proofs",
  "docs/models/verify.td",
  "docs/models/verify-methods.json",
  "docs/specs/LSP-VERIFY-SPEC.md",
  "docs/plans/verify-plan.md",
];

function* verifyFiles() {
  for (const relative of VERIFY_PATHS) {
    const base = path.join(root, relative);
    if (!fs.existsSync(base)) continue;
    if (fs.statSync(base).isDirectory()) yield* walk(base);
    else yield base;
  }
}

const undefinedIds = new Map();
for (const file of verifyFiles()) {
  for (const match of fs.readFileSync(file, "utf8").matchAll(CITATION)) {
    if (!headings.has(match[1])) {
      const where = undefinedIds.get(match[1]) ?? new Set();
      where.add(path.relative(root, file));
      undefinedIds.set(match[1], where);
    }
  }
}

if (duplicates.length > 0) console.error(`duplicate spec headings: ${duplicates.join(", ")}`);
for (const [id, files] of undefinedIds) console.error(`undefined citation [${id}] in ${[...files].join(", ")}`);
if (duplicates.length > 0 || undefinedIds.size > 0) process.exit(1);
console.log(`Every verify spec citation resolves to exactly one definition (${headings.size} headings).`);
