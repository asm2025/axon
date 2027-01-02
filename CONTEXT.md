# Domain glossary

This is the domain glossary for axon. Contract 01 is the authority when the two disagree, and the disagreement is then fixed here.

## Identity and access

**admin**: The user role that manages users (approve, disable, change role), teams left without an active owner, and deployment settings; an admin never reads another owner's sealed secrets or private content. ([01 Identity and access](docs/contracts/01.%20Vision%20and%20architecture.md#identity-and-access-1))

**api_key mode**: The auth mode with one synthetic, `active` `admin` user keyed `(issuer = "axon:api_key", sub = "local")`, whose local key comes from the vault and is accepted on every route, with no IdP needed. ([01 Decisions: Identity and access](docs/contracts/01.%20Vision%20and%20architecture.md#identity-and-access))

**bootstrap admin**: A user who matches `auth.bootstrap` while no active admin exists becomes an `active` `admin`, checked and applied under a Postgres advisory lock. ([01 Decisions: Identity and access](docs/contracts/01.%20Vision%20and%20architecture.md#identity-and-access))

**gateway token**: A static key (`axk_…`) for tools that speak OpenAI or Anthropic APIs, issued to one user for one owner (their personal owner or one of their teams), stored only as a hash and accepted only on the `/v1/*` front doors, never on `/api/v1/*`. ([01 Decisions: Identity and access](docs/contracts/01.%20Vision%20and%20architecture.md#identity-and-access))

**invite**: A single-use team code created by a team owner (valid 7 days, optionally restricted to one email) that a `pending` or `active` user redeems to join the team as `member`; redeeming it never approves the user. ([01 Teams](docs/contracts/01.%20Vision%20and%20architecture.md#teams))

**local user**: The synthetic `active` `admin` user of `api_key` mode; content owned by it stays with it and is reachable only in `api_key` mode, and in `oidc` mode it does not count as a team owner. ([01 Authentication](docs/contracts/01.%20Vision%20and%20architecture.md#authentication))

**member**: A user role that uses axon within their own and their teams' data, and a team role held by team members who are not owners. ([01 Identity and access](docs/contracts/01.%20Vision%20and%20architecture.md#identity-and-access-1))

**OIDC mode**: The default multi-user auth mode (`auth.mode = "oidc"`) that verifies bearer JWTs from one configured issuer. ([01 Decisions: Identity and access](docs/contracts/01.%20Vision%20and%20architecture.md#identity-and-access))

**owner**: An `owners` row of kind `user` or `team` that every owned row belongs to; also the team role whose holders manage membership, team keys, routes, quotas and the limit-policy default for team projects. ([01 Data model](docs/contracts/01.%20Vision%20and%20architecture.md#data-model), [01 Teams](docs/contracts/01.%20Vision%20and%20architecture.md#teams))

**owner scope**: The `OwnerScope { actor, owner }` every owned query goes through; `axon-data` repositories filter by owner and services check that the actor is the owner or a team member with the needed team role. On `/v1/*`, a gateway token fixes its owner, while an OIDC access token or the local key names one with `X-Axon-Owner` (personal when omitted), checked against live membership on every request. ([01 Owner scope](docs/contracts/01.%20Vision%20and%20architecture.md#owner-scope), [05 Owners on the gateway](docs/contracts/05.%20Gateway%20and%20providers.md#owners-on-the-gateway))

**pending**: The user status of a newly provisioned user, who can reach only `GET /api/v1/me` and the invite routes until an admin approves them. ([01 Roles and statuses](docs/contracts/01.%20Vision%20and%20architecture.md#roles-and-statuses))

**principal**: The verified token's `Principal` (user id, role, status, display fields), cached by user id with a configured lifetime and evicted when the user changes. ([02 `axon-auth`](docs/contracts/02.%20Foundation.md#axon-auth))

**team**: A flat group with no nesting and no IdP groups, whose members have role `owner` or `member`; a user can belong to many teams. ([01 Teams](docs/contracts/01.%20Vision%20and%20architecture.md#teams))

**team owner**: A team member with role `owner`, who manages membership, team keys, routes, quotas and the limit-policy default for team projects; a team must keep at least one active owner, and an admin steps in only when disabling a user, or a switch from `api_key` to `oidc` mode, leaves it without one. ([01 Teams](docs/contracts/01.%20Vision%20and%20architecture.md#teams))

**tombstone user**: The fixed-id row created by `0001_InitialSchema.sql` (`issuer = "axon:tombstone"`, status `disabled`) that receives `created_by`/`updated_by` references when a user is deleted; it never signs in and is left out of user lists and admin counts. ([01 User deletion](docs/contracts/01.%20Vision%20and%20architecture.md#user-deletion))

## Gateway

**address rule**: The outbound HTTP rule in `axon-http` that refuses credentials and fragments always, and non-public addresses and plain `http` unless the operator permits the host, checked before sending and at connect time. A base URL a user sets must not hold a query either. ([05 Gateway and providers](docs/contracts/05.%20Gateway%20and%20providers.md#addresses-a-user-can-set))

**alias**: A model name (`auto`, `coder`, or user-defined) that maps to an ordered fallback chain. ([01 Gateway and routing](docs/contracts/01.%20Vision%20and%20architecture.md#gateway-and-routing))

**capability**: A flag a catalog model carries (`vision`, `documents`, `tools`, `json_schema`, `reasoning`, context window, maximum output), which may be unknown, plus provider-level `remote_media` and hosted tools; axon never strips content, and a concrete model that lacks a needed capability, or an alias whose every step lacks the same one, returns 422 `capability_unsupported`. ([01 Gateway and routing](docs/contracts/01.%20Vision%20and%20architecture.md#gateway-and-routing))

**catalog**: The model catalog seeded from LiteLLM's `model_prices_and_context_window.json` and a dated extract of models.dev's reasoning effort levels (`reasoning_efforts.json`), refreshed by the worker, with axon's own overrides on top. ([01 Gateway and routing](docs/contracts/01.%20Vision%20and%20architecture.md#gateway-and-routing))

**credential (sealed)**: A provider API key or Kaggle credential stored in `provider_credentials` and sealed in Postgres with AES-GCM envelope encryption; in memory it is a `secrecy` type. ([01 Data model](docs/contracts/01.%20Vision%20and%20architecture.md#data-model))

**default key**: The key of an owner and provider that a call uses when the route step names none; the first key saved for the pair, changeable, and replaced by the oldest remaining key when deleted. ([05 Keys](docs/contracts/05.%20Gateway%20and%20providers.md#keys-axon-keys))

**fallback**: The router moving to the next healthy, capable step of an alias's chain on 429, 5xx, timeout, a refused key, a missing model or an open circuit, never to another owner's key; streaming falls back only before the first chunk reaches the client. ([01 Gateway and routing](docs/contracts/01.%20Vision%20and%20architecture.md#gateway-and-routing))

**front door**: One of `/v1/chat/completions`, `/v1/responses` and `/v1/messages` (streaming and non-streaming), plus `/v1/models`, each a thin adapter over one normalized request and stream model in `axon-core`. ([01 Gateway and routing](docs/contracts/01.%20Vision%20and%20architecture.md#gateway-and-routing))

**key hint**: The first and last four characters of a secret of at least 20 characters, shown to tell keys apart. ([05 Keys](docs/contracts/05.%20Gateway%20and%20providers.md#keys-axon-keys))

**key status**: `valid`, `auth_failed` or `unchecked`; saving or rotating checks the key, and a key the provider refuses is set to `auth_failed` and skipped until rotated or checked again. ([05 Keys](docs/contracts/05.%20Gateway%20and%20providers.md#keys-axon-keys))

**master key**: A versioned envelope key from `crypto.keys`, given as `v<N>:<base64 32 bytes>`; the highest version seals and every listed version opens. ([02 `axon-crypto`](docs/contracts/02.%20Foundation.md#axon-crypto))

**re-wrap**: Moving a sealed value's data key to the newest master key in `crypto.keys` without opening the value, done in batches by the `secrets_rewrap` worker task. ([05 Rotating the master key](docs/contracts/05.%20Gateway%20and%20providers.md#rotating-the-master-key))

**normalized model**: The request, stream and collected answer in `axon-core` that every front door and provider maps to and from. ([05 Gateway and providers](docs/contracts/05.%20Gateway%20and%20providers.md#the-normalized-model-axon-core))

**opaque state**: A provider's signed value that axon wraps with the provider's name, hands to the client, and returns only to that provider. ([05 Gateway and providers](docs/contracts/05.%20Gateway%20and%20providers.md#the-normalized-model-axon-core))

**provider**: An LLM backend implemented as a compile-time crate on `axon-http` that implements the `Provider` contract; provider-specific auth, request and response shapes, rate-limit headers and stream formats never leave its crate. ([01 Gateway and routing](docs/contracts/01.%20Vision%20and%20architecture.md#gateway-and-routing))

**quota**: A per-team daily request cap and token cap on calls made for the team, off by default, with a team default and per-member overrides reset at 00:00 UTC; over the cap returns 429 `quota_exceeded` with the reset time, and personal calls are never capped. ([01 Gateway and routing](docs/contracts/01.%20Vision%20and%20architecture.md#gateway-and-routing))

**route**: The data row for an alias and its ordered steps (`provider_id`, `model_id`, `credential_id`). ([01 Data model](docs/contracts/01.%20Vision%20and%20architecture.md#data-model))

**usage event**: One metrics-only row per admitted gateway call in `usage_events` (times, token counts, estimate flag, steps tried, outcome and error code, ids), never prompts, answers or keys; a call that is canceled or failed still records one. ([05 Usage](docs/contracts/05.%20Gateway%20and%20providers.md#usage))

**route step**: One entry in a route's ordered fallback chain, naming a `provider_id`, `model_id` and `credential_id`. ([01 Data model](docs/contracts/01.%20Vision%20and%20architecture.md#data-model))

## Agents and the CLI manager

**device**: A user's paired machine, used for teleport and remote runs; paired runners authenticate with their revocable device key, not a gateway token. ([01 Agents and the CLI manager](docs/contracts/01.%20Vision%20and%20architecture.md#agents-and-the-cli-manager))

**handoff**: Switching a thread mid-way to another CLI or model; the new agent receives a budgeted selection of the history (16k tokens by default) and can read the rest on demand. ([01 Agents and the CLI manager](docs/contracts/01.%20Vision%20and%20architecture.md#agents-and-the-cli-manager))

**limit policy**: An ordered list of steps for a `usage_limited` thread (switch profile, continue through the gateway, hand off to another CLI, or hand off to `axon code`), each automatic or ask-first, also holding the handoff history budget, which profiles may be used, and whether to switch back when the original limit resets; set per thread, per project and as an owner's default (the team's for a team project, the user's for a personal one), where the most specific wins. ([01 Agents and the CLI manager](docs/contracts/01.%20Vision%20and%20architecture.md#agents-and-the-cli-manager))

**profile**: A CLI plus a login home (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, …) plus a label, stored locally only. ([01 Agents and the CLI manager](docs/contracts/01.%20Vision%20and%20architecture.md#agents-and-the-cli-manager))

**project key**: The normalized git `origin` URL (`github.com/owner/repo`) or, without a remote, an id in `.axon/project.toml`; sessions are listed by project key plus the working subfolder. ([01 Agents and the CLI manager](docs/contracts/01.%20Vision%20and%20architecture.md#agents-and-the-cli-manager))

**runner**: A paired machine with a revocable device key that accepts work from schedules, the web and Flutter apps, and chat channels, running only in allow-listed projects. ([01 Agents and the CLI manager](docs/contracts/01.%20Vision%20and%20architecture.md#agents-and-the-cli-manager))

**session**: An interactive run of the real CLI in a PTY, shown unchanged in tabs or splits; chat conversations and `axon code` sessions are stored on the server and resumable from any device. ([01 Agents and the CLI manager](docs/contracts/01.%20Vision%20and%20architecture.md#agents-and-the-cli-manager))

**thread**: One line of work in a project, which stays the same thread when a handoff moves it to another CLI or model; it becomes `usage_limited` when its CLI hits a limit, and the limit policy then applies to it. ([01 Agents and the CLI manager](docs/contracts/01.%20Vision%20and%20architecture.md#agents-and-the-cli-manager))

**teleport**: Moving a session between devices with its session state and its git state, through a WIP commit pushed to a hidden `refs/axon/teleport/<id>` ref or, without a remote, a sealed, size-capped git bundle relayed by the server. ([01 Agents and the CLI manager](docs/contracts/01.%20Vision%20and%20architecture.md#agents-and-the-cli-manager))

## Operations

**environment**: The `AXON_ENV` selection of `development`, `qa` or `production`; any other value fails startup, and it selects `backend/config/<env>.toml` and that environment's vault folder. ([02 Environments and configuration](docs/contracts/02.%20Foundation.md#environments-and-configuration))

**process role**: The `AXON_ROLE` value `api` (serves HTTP), `worker` (periodic tasks and health endpoints on `server.worker_bind`) or `all` (both in one process, the default when unset). ([02 Process roles](docs/contracts/02.%20Foundation.md#process-roles))

**vault**: The git-ignored `!ref/vault/<env>/` folders holding one `KEY=value` file per consumer with secrets only, whose 7-Zip encrypted archive `!ref/vault.7z` is committed. ([03 Vault](docs/contracts/03.%20Infrastructure%20and%20tooling.md#vault))
