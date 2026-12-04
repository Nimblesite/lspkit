---
name: verify-release
description: After an lspkit release, tests every open issue the release may have fixed against the RELEASED published crates and npm package, logs the evidence on each issue, and closes only the ones that pass. Use after a release goes live, or when the user says "verify the release", "close fixed issues", or "check tickets against the release".
---

# Verify Release

Issues close only on evidence from the **released** lspkit. A workspace build, `path`/`git` dependency or local tarball proves nothing: its evidence is void and the issue stays open.
Running this skill is the user asking to close verified issues (AGENTS.md: close only when asked).

## 1. Install the release

```
V=$(gh release view --json tagName -q .tagName | sed 's/^v//')
cargo new --bin /tmp/lspkit-verify && cd /tmp/lspkit-verify
cargo add lspkit@=$V lsp-profiler@=$V lspkit-server@=$V
npm view @nimblesite/lsp-profiler-ui@$V version
```

lspkit ships no binaries: crates.io and npm are the release ([REL-CONSUMER-ASSETS]). **Prove what you're testing:** `cargo tree -i lspkit` must show `lspkit v$V` from the registry, with no `path`/`git` source, and `npm view` must print `$V`. Repro in that scratch consumer, never in this workspace. On a mismatch, 🛑 stop and report.

## 2. Collect candidates

Open issues touched since the previous tag: those referenced in PRs or commits between the two tags (`git log v<prev>..v$V`, `gh pr list --state merged --search "merged:>=<prev-date>"`), plus any open issue whose area the diff touched. Skip nothing because it looks unrelated.

## 3. Test each issue against the release

- Reproduce using the issue's own **Steps To Reproduce** and acceptance criteria, exactly, with the published crates and npm package.
- Run the pinning test named in the fix PR, and confirm it exists on the release tag (`git show v$V:<path>`). No pinning test means the fix isn't verified: write one, land it through the `release` skill, and leave the issue open.
- Repeat with permutations: the original input plus variants (other inputs, edge sizes, platforms) where the issue allows.

## 4. Log evidence on the issue (always, pass or fail)

```
gh issue comment <n> --body-file <file>
```

The comment holds:
- **Version tested:** the pasted version proof from step 1, OS, and install channel
- **Steps:** the exact commands and UI actions
- **Inputs:** the repo or fixture, and its commit
- **Observed:** the actual output, figures and screenshots, not "works"
- **Verdict:** ✅ fixed in X.Y.Z / 🔴 still reproduces in X.Y.Z

## 5. Close or keep

- ✅ Close only when every step passed on the released version: `gh issue close <n> --reason completed`.
- 🔴 Keep it open, add the `regression` label if the issue was said to be fixed, and feed it into the next `release` loop.
- ❌ Closing via PR keywords, closing without a version-stamped evidence comment, or closing on a dev build's result.

Pi agents may run repros; their evidence counts only after you rerun it yourself on the published crates and npm package (see `release` → Pi agents).

Report: version tested, issues closed, issues still open with the reason.
