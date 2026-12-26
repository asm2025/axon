# I1: Repository hygiene Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Give the repository its final ignore and attribute rules, its editor settings, the logo copies, the notices file, the domain glossary, the ADR folder and the first agent guide, so that a clean clone tracks everything it needs and nothing a developer machine generates.

**Architecture:** Documentation and repository configuration only; no Rust, script or Docker file changes. `.gitignore` is rewritten around the escaped `!ref/` and `!tmp/` rules of contract 03 and loses the broad rules (`debug`, `**/certs/`, `/!ref/vault`, `mobile/…`) that would hide files later phases commit. Placeholder `.gitkeep` files fix the layout of the ignored folders. `AGENTS.md` is canonical and `CLAUDE.md` only imports it.

**Tech Stack:** Git (ignore and attribute rules), EditorConfig, Markdown.

**Spec:** `docs/contracts/03. Infrastructure and tooling.md` (phase I1, [The archive](../contracts/03.%20Infrastructure%20and%20tooling.md#the-archive), [Repository files](../contracts/03.%20Infrastructure%20and%20tooling.md#repository-files)), with `docs/contracts/01. Vision and architecture.md` ([Engineering standards](../contracts/01.%20Vision%20and%20architecture.md#engineering-standards), [Repository layout](../contracts/01.%20Vision%20and%20architecture.md#repository-layout), [Identity and access](../contracts/01.%20Vision%20and%20architecture.md#identity-and-access-1) and its decisions ([Decisions: Identity and access](../contracts/01.%20Vision%20and%20architecture.md#identity-and-access)), [Data model](../contracts/01.%20Vision%20and%20architecture.md#data-model)).

**Prerequisite:** contract 02 is complete (F8 closed at `9fa8094`). I1 needs nothing from it; it is simply the next phase in 03's order (`I1 -> I2 -> I3 -> I4 -> I5`).

**Carried-over work:** scanned every `docs/plans/*-deferred.md` and `*-verification.md`. No open entry has an I1 trigger: the open deferred entries wait for 03 I6/I7 (`aws-lc-sys` in the image, the separate `axon-server` test invocation, the clippy unresolved-path check), 04 C5 and contract 05; the open verification entries wait for 03 I4, I6 and I7. Nothing is pulled in.

## Global Constraints

- Every path is relative to the repository root. No file under `backend/`, `docs/contracts/` (except the two `Repository files` bullets of contract 03 that Task 3 changes), `docs/plans/` (except this plan) or `docs/design/` changes.
- The gitignore rules for `!ref/` and `!tmp/` are written exactly as contract 03 gives them, with `!` escaped as `\!`:

  ```gitignore
  \!ref/vault/**
  !\!ref/vault/*/
  !\!ref/vault/*/.gitkeep
  \!ref/backups/
  \!tmp/*
  !\!tmp/.gitkeep
  ```

- `.gitkeep` files are empty (zero bytes).
- `assets/*.svg` are byte-identical copies of `docs/design/system/assets/Logos/*.svg` (04's `cargo xtask tokens --check` will fail on any difference).
- `CLAUDE.md` contains exactly the line `@AGENTS.md` and a final newline.
- US English everywhere (color, behavior, license as noun and verb, catalog).
- No personal data (names, email addresses) in any new file. The design-system seed users `admin@axongw.dev` and `member@axongw.local` are fixtures, not personal data.
- Commit messages are Conventional Commits and end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`, passed as a second `-m`. Each commit stages only its task's **Files** list.

## Review Focus

- **A `debug` folder in the Flutter app is committed, not ignored.** The current bare `debug` rule would hide `app/android/app/src/debug/` (the debug-only manifest and the dev trust configuration of 04) without any warning. Probe path in Task 1: `app/android/app/src/debug/AndroidManifest.xml` must not be ignored.
- **An operator's real environment file never shows up as untracked.** `deploy/env/qa.env` (a copy of `qa.env.example` with secrets, 03 I6) and `web/.env.local` must be ignored, while `deploy/env/qa.env.example` and `docker/.env.example` stay visible. Probe paths in Task 1.
- **A stray file in the vault folder stays ignored.** Anything under `!ref/vault/` other than the three `<env>/.gitkeep` files is ignored, including a file directly in `!ref/vault/` and a file in an environment folder not yet known; `!ref/vault.7z` is never ignored. Probe paths in Task 1.
- **A release keystore is never committed.** `app/android/app/upload-keystore.jks` and any `*.keystore` are ignored. Probe paths in Task 1.
- **Line endings do not drift on a Windows checkout.** `git add --renormalize .` after the rewrite changes nothing, and `git check-attr eol` reports `lf` for a shell script, a fake, `backend/openapi.json` and an SVG. Task 1, Step 4.

## Out of scope (owned elsewhere)

- Executable bits on `*.sh` and the fakes (`git update-index --chmod=+x`): I2, with the first scripts.
- `.dockerignore`: I6. `.github/`: I7. `README.md`, `docs/scripts.md`, `docs/configuration.md`, the vault risk in `docs/security.md`, the operator-script sections of `docs/deployment.md`, and `.claude/skills/scripts/SKILL.md`: I8.
- `web/AGENTS.md` and `app/AGENTS.md`, and the TTF copies of the fonts: 04.
- The Lucide, shadcn/ui and LiteLLM notices: 04 and 05 add them with the code that uses them.

## File structure

```text
.gitignore                         # rewritten (Task 1)
.gitattributes                     # unchanged; verified (Task 1)
!ref/vault/{development,qa,production}/.gitkeep
!tmp/.gitkeep
docker/shared/nginx/certs/.gitkeep
docs/adr/.gitkeep
.editorconfig                      # (Task 2)
assets/*.svg                       # 7 copies of the design-system logos (Task 2)
THIRD_PARTY_NOTICES.md             # (Task 3)
CONTEXT.md                         # domain glossary (Task 3)
AGENTS.md, CLAUDE.md               # (Task 4)
```

---

### Task 0: Commit this plan

**Files:**

- Create: `docs/plans/2026-12-20-i1-repository-hygiene.md` (this plan, untracked until now)

The plan must be tracked before Task 1, or its `??` line breaks the `git status` expectations of Task 1, Step 4, and the fresh clone of Task 5 lacks it.

- [x] **Step 1: Commit**

```bash
git add docs/plans/2026-12-20-i1-repository-hygiene.md
git commit -m "docs: add the I1 plan" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
git status --short
```

Expected: `git status --short` prints nothing.

---

### Task 1: Ignore rules and the placeholder folders

**Files:**

- Modify: `.gitignore` (rewrite)
- Create: `!ref/vault/development/.gitkeep`, `!ref/vault/qa/.gitkeep`, `!ref/vault/production/.gitkeep`, `!tmp/.gitkeep`, `docker/shared/nginx/certs/.gitkeep`, `docs/adr/.gitkeep`

**Interfaces:**

- Produces: the probe lists below, which Task 5 reuses in a fresh clone.

- [x] **Step 1: Write the probe and run it against the current rules**

Save as `$CLAUDE_JOB_DIR/tmp/ignore-probe.sh` (outside the repository; with no job directory, use `!tmp/ignore-probe.sh`, which the new rules ignore):

```bash
#!/usr/bin/env bash
# Usage: ignore-probe.sh <repo>. Exit 1 when any path is on the wrong side.
set -u
cd "$1" || exit 2
fail=0
must_ignore=(
  '!ref/vault/development/axon.env' '!ref/vault/qa/postgres.env' '!ref/vault/production/zitadel.env'
  '!ref/vault/stray.txt' '!ref/vault/staging/axon.env' '!ref/backups/axon-development-20261220T000000Z.dump'
  '!tmp/scratch.txt' 'docker/.env' 'docker/shared/nginx/certs/axongw.local.key'
  'docker/shared/nginx/certs/axongw.local.pfx' 'docker/shared/nginx/certs/axon-dev-ca.crt'
  'docker/zitadel/machinekey/zitadel-admin-sa.json' 'backend/config/local.toml'
  'backend/target/debug/axon.exe' 'app/rust/target/debug/libbridge.so' 'backend/crates/core/src/lib.rs.bk'
  'web/node_modules/react/index.js' 'web/dist/index.html' 'web/coverage/index.html' 'web/.env.local'
  'app/build/app.apk' 'app/.dart_tool/package_config.json' 'app/coverage/lcov.info'
  'app/android/key.properties' 'app/android/app/upload-keystore.jks' 'app/android/release.keystore'
  'app/android/local.properties' 'app/ios/Pods/Manifest.lock' 'app/assets/dev/axon-dev-ca.crt'
  'deploy/env/qa.env' '.env' '.data/media/x.bin' '.claude/worktrees/x/README.md'
)
must_track=(
  '!ref/vault.7z' '!ref/vault/development/.gitkeep' '!ref/vault/qa/.gitkeep' '!ref/vault/production/.gitkeep'
  '!tmp/.gitkeep' 'docker/shared/nginx/certs/.gitkeep' 'docs/adr/.gitkeep'
  'docker/.env.example' 'deploy/env/qa.env.example' 'backend/config/development.toml'
  'backend/crates/core/src/lib.rs' 'backend/.sqlx/query-0.json' 'assets/axon-mark.svg'
  'app/android/app/src/debug/AndroidManifest.xml' 'app/android/app/src/debug/res/xml/network_security_config.xml'
  'app/lib/main.dart' 'web/src/main.tsx' 'docker/zitadel/steps.yaml' '.claude/skills/scripts/SKILL.md'
)
for p in "${must_ignore[@]}"; do
  git check-ignore -q --no-index -- "$p" || { echo "NOT IGNORED: $p"; fail=1; }
done
for p in "${must_track[@]}"; do
  if git check-ignore -q --no-index -- "$p"; then echo "IGNORED: $p"; fail=1; fi
done
[ "$fail" = 0 ] && echo "probe: ok"
exit "$fail"
```

Run: `bash "$CLAUDE_JOB_DIR/tmp/ignore-probe.sh" "$PWD"`
Expected: exit 1, with at least `IGNORED: !ref/vault/development/.gitkeep`, `IGNORED: docker/shared/nginx/certs/.gitkeep`, `IGNORED: app/android/app/src/debug/AndroidManifest.xml` and `NOT IGNORED: deploy/env/qa.env`.

- [x] **Step 2: Rewrite `.gitignore`**

Sections in this order, each with a one-line comment saying why:

1. Rust: `**/target/`, `**/*.rs.bk`, `*.pdb`, `**/mutants.out*/`. No bare `debug` or `target` rule.
2. Local config and environment files: `backend/config/local.toml`, `.env`, `.env.*`, `!.env.example`, `docker/.env`, `deploy/env/*.env`.
3. Key material: `*.pem`, `*.key`, `*.crt`, `*.p12`, `*.pfx`, `*.jks`, `*.keystore`; `docker/shared/nginx/certs/*` with `!docker/shared/nginx/certs/.gitkeep`; `docker/zitadel/machinekey/`. No `**/certs/` rule.
4. The vault, backups and scratch: the six escaped lines of the Global Constraints, verbatim, with the comment that a leading `!` is gitignore's negation operator and is escaped.
5. Web: `web/node_modules/`, `web/dist/`, `web/coverage/`, `web/test-results/`, `web/playwright-report/`.
6. Flutter (`app/`): `app/build/`, `app/.dart_tool/`, `app/.flutter-plugins`, `app/.flutter-plugins-dependencies`, `app/coverage/`, `app/android/key.properties`, `app/android/.gradle/`, `app/android/local.properties`, `app/ios/Pods/`, `app/ios/Flutter/Generated.xcconfig`, `app/assets/dev/*.crt`. No `mobile/` entry remains.
7. Local data and tools: `.data/`, `.claude/worktrees/`.

The RustRover comment block is dropped.

- [x] **Step 3: Create the six empty `.gitkeep` files and stage them**

```bash
mkdir -p '!ref/vault/development' '!ref/vault/qa' '!ref/vault/production' '!tmp' docker/shared/nginx/certs docs/adr
touch '!ref/vault/development/.gitkeep' '!ref/vault/qa/.gitkeep' '!ref/vault/production/.gitkeep' \
      '!tmp/.gitkeep' docker/shared/nginx/certs/.gitkeep docs/adr/.gitkeep
git add .gitignore '!ref/vault/development/.gitkeep' '!ref/vault/qa/.gitkeep' '!ref/vault/production/.gitkeep' \
        '!tmp/.gitkeep' docker/shared/nginx/certs/.gitkeep docs/adr/.gitkeep
```

Expected: `git add` names no ignored path (it would refuse one without `-f`; never pass `-f`).

- [x] **Step 4: Verify the rules and the attributes**

Run, in order:

1. `bash "$CLAUDE_JOB_DIR/tmp/ignore-probe.sh" "$PWD"`. Expected: `probe: ok`, exit 0.
2. `git ls-files -ci --exclude-standard`. Expected: no output (no tracked path is ignored).
3. `git check-attr eol -- scripts/x.sh tests/scripts/fakes/docker backend/openapi.json assets/axon-mark.svg docker/x.yml backend/.sqlx/query-0.json`. Expected: `eol: lf` for each. `.gitattributes` needs no change: it already holds every entry contract 03 lists and none for `mobile/`, a mail crate or per-crate `.sqlx`.
4. `git add --renormalize . && git status --short`. Expected: only the seven paths of this task, all `A` or `M`; nothing else renormalized.
5. `git status --short --ignored`. Expected: the ignored lines are only local paths (`backend/target/`, `.claude/`, `.superpowers/` and the like); no `.gitkeep` and no file under `docs/` or `backend/` other than `backend/target/`.

- [x] **Step 5: Commit**

```bash
git commit -m "chore: rewrite the ignore rules and keep the ignored folders' layout" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 2: Editor settings and the logo copies

**Files:**

- Create: `.editorconfig`
- Create: `assets/axon-app-icon.svg`, `assets/axon-lockup.svg`, `assets/axon-lockup-on-dark.svg`, `assets/axon-lockup-on-light.svg`, `assets/axon-mark.svg`, `assets/axon-mark-on-dark.svg`, `assets/axon-mark-on-light.svg`

- [x] **Step 1: Write `.editorconfig`**

`root = true`, then, in this order (later sections win):

| Section                                                                      | Settings                                                                                                                                       |
| ---------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| `[*]`                                                                        | `charset = utf-8`, `insert_final_newline = true`, `indent_style = space`                                                                       |
| `[*.{rs,toml,sh,ps1}]` and the extensionless fakes `[tests/scripts/fakes/*]` | `indent_size = 4`                                                                                                                              |
| `[*.{dart,ts,tsx,js,jsx,mjs,cjs,css,html,json,yml,yaml}]`                    | `indent_size = 2`                                                                                                                              |
| `[docs/design/system/**]`                                                    | `indent_size = 4` (the design system's JSON, CSS and most of its HTML previews already use 4; contract 03 asks for one section for the folder) |

No other setting (no `end_of_line`: `.gitattributes` owns line endings; no `trim_trailing_whitespace`: the contract does not ask for it, and Markdown line breaks use it).

- [x] **Step 2: Check the existing files already match**

Run: `head -3 backend/openapi.json docs/design/system/tokens.json backend/Cargo.toml; for f in $(find docs/design/system -name '*.json' -o -name '*.css' -o -name '*.html'); do printf '%s %s\n' "$(grep -m1 -o '^ \+' "$f" | awk '{print length}')" "$f"; done | sort`
Expected: `openapi.json` indents by 2, `tokens.json` by 4, `Cargo.toml` by 4. Under `docs/design/system/`, every JSON and CSS file and 8 of the 12 `preview.html` files indent by 4; the other four previews (`Button`, `Input`, `StatusBadge`, `ThemeSwitcher`) indent by 2 and stay as they are (I1 reformats no design file; an editor applies the section only to new edits). Any other count means the design system changed since this plan: pick the majority indent for the section and note it in the commit body.

- [x] **Step 3: Copy the logos**

```bash
mkdir -p assets
cp docs/design/system/assets/Logos/*.svg assets/
```

Only the seven SVGs; the design system's `README.md` stays where it is.

- [x] **Step 4: Verify the copies**

Run: `for f in docs/design/system/assets/Logos/*.svg; do cmp "$f" "assets/$(basename "$f")" || echo "DIFF $f"; done; ls assets | wc -l; git add .editorconfig assets && git ls-files --eol assets`
Expected: no `DIFF` line; `7`; every `assets/*.svg` shows `i/lf` with `attr/text eol=lf`.

- [x] **Step 5: Commit**

```bash
git commit -m "chore: add the editor settings and the logo copies" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 3: Notices and the domain glossary

**Files:**

- Create: `THIRD_PARTY_NOTICES.md`, `CONTEXT.md`
- Modify: `docs/contracts/03. Infrastructure and tooling.md` (the `.gitignore` and `THIRD_PARTY_NOTICES.md` bullets of [Repository files](../contracts/03.%20Infrastructure%20and%20tooling.md#repository-files))

- [x] **Step 1: Write `THIRD_PARTY_NOTICES.md`**

Layout: a title, one paragraph ("axon is MIT-licensed (see `LICENSE`). It ships or adapts the third-party works below under their own licenses."), then these sections in order:

1. **Fonts.** The variable WOFF2 files in `docs/design/system/fonts/` are already committed, so they are credited now, not at 04: Bricolage Grotesque, Onest and JetBrains Mono, each with its copyright line, upstream URL and "SIL Open Font License, Version 1.1"; then the full OFL 1.1 text once, verbatim, in a fenced block. The font files carry only a license notice and URL (name IDs 13 and 14), not the full text, so never write it from memory: copy it from the upstream `OFL.txt` of one of the three families (for example `https://raw.githubusercontent.com/JetBrains/JetBrainsMono/master/OFL.txt`), from the line `SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007` to the end, dropping the family's own copyright lines above it; check it against `https://openfontlicense.org/open-font-license-official-text/` (same preamble, definitions, five permissions and conditions, termination and disclaimer). Take each copyright line from the font itself (its `name` table, name ID 0), not from memory: create a throwaway venv under `!tmp/` (`python -m venv '!tmp/fontvenv'`, install `fonttools` and `brotli`), print name ID 0 of each `*.woff2`, then delete the venv. Expected lines, to compare against: `Copyright 2022 The Bricolage Grotesque Project Authors (https://github.com/ateliertriay/bricolage)`, `Copyright 2021 The Onest Project Authors (https://github.com/simpletype-pro/Onest)`, `Copyright 2020 The JetBrains Mono Project Authors (https://github.com/JetBrains/JetBrainsMono)`. Where the font says otherwise, the font wins.
2. **Icons**, 3. **Web components**, 4. **Model catalog data**: each heading with the single line `None yet.` and the contract that fills it (Lucide, ISC: contract 04; shadcn/ui, MIT: contract 04; LiteLLM catalog data, MIT: contract 05).

- [x] **Step 2: Align contract 03 with the fonts section and the new ignore rules**

1. In the `THIRD_PARTY_NOTICES.md` bullet, replace `from 04, the three font families (SIL Open Font License), Lucide icons (ISC) and the shadcn/ui components copied into \`web/\` (MIT)`with`the three font families (SIL Open Font License) from I1, because \`docs/design/system/fonts/\` already ships them; from 04, Lucide icons (ISC) and the shadcn/ui components copied into \`web/\` (MIT)`.
2. In the `.gitignore` bullet, Task 1 added rules the contract does not name. Replace `` `docker/zitadel/machinekey/`; `` with `` `docker/zitadel/machinekey/`; `deploy/env/*.env` (an operator's filled-in copy of an `.env.example`); keystores (`*.jks`, `*.keystore`) beside the other key files; ``, and replace `(\`**/certs/\`, \`/!ref/vault\`) are replaced, not kept beside the new ones.`with`(\`**/certs/\`, \`/!ref/vault\`), and the bare \`debug\` and \`target\` rules that would hide \`app/android/app/src/debug/\`, are replaced, not kept beside the new ones.`

Nothing else in the contracts changes (04's C1 check still credits the families as shipped in the web and Flutter copies).

- [x] **Step 3: Write `CONTEXT.md`**

A title, one paragraph saying it is the domain glossary and that contract 01 is the authority when the two disagree (and that the disagreement is then fixed here), then one `##` section per group with terms in alphabetical order. Each entry is `**Term**: one or two sentences.` followed by the contract section it comes from as a relative link. Define each term from its source only; add no behavior the contracts do not state. Terms and sources:

| Group                      | Terms                                                                                                                                                                | Source                                                                                                                                                                                                                                                                                                                  |
| -------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Identity and access        | admin, api_key mode, bootstrap admin, gateway token, invite, local user, member, OIDC mode, owner, owner scope, pending, principal, team, team owner, tombstone user | 01 [Identity and access](docs/contracts/01.%20Vision%20and%20architecture.md#identity-and-access-1), [Decisions: Identity and access](docs/contracts/01.%20Vision%20and%20architecture.md#identity-and-access), [Data model](docs/contracts/01.%20Vision%20and%20architecture.md#data-model); principal: 02 `axon-auth` |
| Gateway                    | alias, capability, catalog, credential (sealed), fallback, front door, master key, provider, quota, route, route step                                                | 01 [Gateway and routing](docs/contracts/01.%20Vision%20and%20architecture.md#gateway-and-routing), [Data model](docs/contracts/01.%20Vision%20and%20architecture.md#data-model); master key: 02 `axon-crypto`                                                                                                           |
| Agents and the CLI manager | device, handoff, limit policy, profile, project key, runner, session, teleport                                                                                       | 01 [Agents and the CLI manager](docs/contracts/01.%20Vision%20and%20architecture.md#agents-and-the-cli-manager)                                                                                                                                                                                                         |
| Operations                 | environment (`development`, `qa`, `production`), process role (`api`, `worker`, `all`), vault                                                                        | 02 [Environments and configuration](docs/contracts/02.%20Foundation.md#environments-and-configuration), [Process roles](docs/contracts/02.%20Foundation.md#process-roles); 03 [Vault](docs/contracts/03.%20Infrastructure%20and%20tooling.md#vault)                                                                     |

Before writing the links, confirm each anchor against the headings (`grep -n '^#' docs/contracts/0[123]*.md`); GitHub suffixes `-1` to the second `Identity and access` heading, which is the top-level section (the first is the subsection under Decisions).

- [x] **Step 4: Verify**

Run: `grep -c '^\*\*' CONTEXT.md; grep -n 'mobile\|British\|colour\|behaviour\|licence' CONTEXT.md THIRD_PARTY_NOTICES.md; grep -n 'from I1' "docs/contracts/03. Infrastructure and tooling.md"; grep -c 'deploy/env/\*\.env\|bare .debug.' "docs/contracts/03. Infrastructure and tooling.md"; grep -n 'SIL OPEN FONT LICENSE Version 1.1\|DISCLAIMER' THIRD_PARTY_NOTICES.md`
Expected: `37` (one line per term); no match from the second `grep`; one match from the third; `1` from the fourth (both phrases sit in the one `.gitignore` bullet); two lines from the fifth.

- [x] **Step 5: Commit**

```bash
git add THIRD_PARTY_NOTICES.md CONTEXT.md "docs/contracts/03. Infrastructure and tooling.md"
git commit -m "docs: add the third-party notices and the domain glossary" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 4: The agent guide

**Files:**

- Create: `AGENTS.md`, `CLAUDE.md`

- [x] **Step 1: Write `AGENTS.md`**

It describes the repository as it is after I1 and links to the contracts instead of repeating them. Sections, in order:

1. **axon**: two sentences on what axon is (01 Objective) and a pointer to `CONTEXT.md` for terms.
2. **Layout**: one line per top-level folder that holds files today (`backend/`, `docs/`, `assets/`, `!ref/`, `!tmp/`, `docker/`), and a link to 01 [Repository layout](docs/contracts/01.%20Vision%20and%20architecture.md#repository-layout) for the full target layout.
3. **Stack**: Rust at the release pinned in `backend/rust-toolchain.toml` (edition 2024), tokio, axum, sqlx on PostgreSQL 18, utoipa; the web (React) and Flutter clients arrive with contract 04.
4. **Commands**, in one `bash` block, all run in `backend/`: `cargo fmt --check`; `cargo clippy --workspace --all-targets --all-features -- -D warnings`; `cargo test --workspace` (needs `DATABASE_URL` pointing at a Postgres server where the user may create databases, for `#[sqlx::test]`; never print it); `cargo test -p axon-server` in its own invocation (the reason from `2026-12-13-f6-api-server-and-worker-deferred-done.md`: a combined run unifies `axon-api`'s `testkit` feature); `cargo deny check`; `cargo sqlx prepare --workspace --check` (also needs `DATABASE_URL`: it checks the queries against a live database); `cargo xtask openapi` and `cargo xtask openapi --check`; `cargo serve`; `cargo cli <args>`; and the two single-feature checks `cargo check -p axon --no-default-features --features server` and `--features cli`.
5. **Rules** (bullets, each with a link to its 01 or 02 section, except the one marked house practice): US English in everything, including identifiers and wire values; every concern has one owner (link to 01's table), so look there before adding a helper; `reqwest` only through `axon-http`; library errors are `thiserror`, `anyhow` only in `axon-server`, `axon-cli`, the `axon` bin and `xtask`; no `unwrap`, `expect` or `panic!` outside tests (01 [Rust practices](docs/contracts/01.%20Vision%20and%20architecture.md#rust-practices)); as house practice, not a contract rule and not enforced by a lint, a lint that cannot be fixed is silenced with a scoped `#[expect(…, reason = "…")]` rather than `#[allow]`, except on generated code, which keeps the `#[allow]` its generator or contract requires (04's `frb_generated.rs`); secrets are `secrecy` types, every `#[instrument]` uses `skip_all`, and new secret handling gets a redaction test; no blocking calls on runtime threads; `0001_InitialSchema.sql` is edited in place until the first release; `[profile.dev] debug = "line-tables-only"` stays the committed default; generated files (`backend/openapi.json`, `backend/.sqlx/`) are regenerated, never edited by hand; commits are Conventional Commits.
6. **Contracts, specs and plans**: contracts in `docs/contracts/` named `NN. Title.md` and treated as one consistent set (a disagreement is fixed in the contracts); specs in `docs/specs/` and plans in `docs/plans/`, named `YYYY-MM-DD-kebab-name.md`; a plan's companions `-deferred.md` (agent work with a trigger), `-verification.md` (human checks), `-verification-deferred.md` (human checks waiting on an outside condition) and their `-done` forms; ADRs in `docs/adr/`.
7. **Operator scripts**: one sentence: the six root scripts (`compose`, `db`, `vault`, `doctor`, `cert`, `js`) arrive with contract 03 phases I2 to I8, each phase adds its script here, and nobody types the compose `-f` chain by hand once `compose` exists.

- [x] **Step 2: Write `CLAUDE.md`**

Exactly `@AGENTS.md` and a newline.

- [x] **Step 3: Verify**

Run: `cat CLAUDE.md | od -c | head -2; grep -o 'docs/[^)#]*\.md' AGENTS.md | sed 's/%20/ /g' | sort -u | while read -r p; do [ -e "$p" ] || echo "MISSING $p"; done; grep -n -i 'colour\|behaviour\|licence\|organis\|mobile/' AGENTS.md`
Expected: `@ A G E N T S . m d \n`; no `MISSING` line; no match.

- [x] **Step 4: Commit**

```bash
git add AGENTS.md CLAUDE.md
git commit -m "docs: add the first agent guide" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

---

### Task 5: Exit gate in a fresh clone

**Files:**

- Modify: `docs/plans/2026-12-20-i1-repository-hygiene.md` (tick the steps, note the gate result under this task)

No code or test suite changes in I1, so no `cargo` run is needed; the gate is the contract's exit check, run against a clone rather than the working tree, so local ignores and leftovers cannot hide a mistake.

- [x] **Step 1: Clone and check the clean state**

```bash
clone="$CLAUDE_JOB_DIR/tmp/i1-clone"; rm -rf "$clone"; git clone -q . "$clone"
git -C "$clone" status --short --untracked-files=all
git -C "$clone" ls-files -ci --exclude-standard
git -C "$clone" ls-files '!ref/vault/development/.gitkeep' '!ref/vault/qa/.gitkeep' '!ref/vault/production/.gitkeep' '!tmp/.gitkeep' docker/shared/nginx/certs/.gitkeep docs/adr/.gitkeep
```

Expected: the first two print nothing; the third prints all six paths.

- [x] **Step 2: Simulate a working developer machine in the clone**

Create every `must_ignore` path of the Task 1 probe as a real file in the clone (`mkdir -p "$(dirname "$p")" && echo x > "$p"`), then run `git -C "$clone" status --short --untracked-files=all`.
Expected: no output. Then create `deploy/env/qa.env.example` and `app/android/app/src/debug/AndroidManifest.xml` there and run the same status.
Expected: exactly those two paths, as `??`.

- [x] **Step 3: Remove the clone and the probe, record the result, commit**

Delete `$clone` and the probe script. Under this task, add a `**Result:**` line naming the commit the gate ran on and the three expectations met.

```bash
git add docs/plans/2026-12-20-i1-repository-hygiene.md
git commit -m "docs: record the I1 exit gate" -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
```

I1 writes no `-deferred.md` or `-verification.md`: every check is mechanical and runs here. If execution finds an issue it cannot fix within I1, it goes to `docs/plans/2026-12-20-i1-repository-hygiene-deferred.md` with a trigger, per the repository rules.

**Result:** Exit gate run on commit `3fd0ce6` in a fresh clone: the clean clone's `git status --short --untracked-files=all` and `git ls-files -ci --exclude-standard` printed nothing and all six `.gitkeep` paths are tracked; creating every `must_ignore` path left `git status` empty; adding `deploy/env/qa.env.example` and `app/android/app/src/debug/AndroidManifest.xml` showed exactly those two paths as `??`.

**Change after the gate:** `4242142` removed the three `!ref/vault/<env>/.gitkeep` files by choice: `vault unpack` and `vault init` create the environment folders, so nothing under `!ref/vault/` is tracked. Contract 03 ([The archive](../contracts/03.%20Infrastructure%20and%20tooling.md#the-archive), the `vault pack` row and the `.gitignore` bullet), `.gitignore` (now `\!ref/vault/`) and `AGENTS.md` were aligned with it; the vault `.gitkeep` entries of the Task 1 probe and Task 5 no longer apply.
