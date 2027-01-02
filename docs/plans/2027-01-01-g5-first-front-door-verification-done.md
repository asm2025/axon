# G5: First front door — Human Verification

Checks that need local data deletion, real provider keys or a live OpenCode run. Each entry names why an agent cannot do it and its trigger. All entries trigger at the **G5 exit**.

## 1. Recreate the local development database

`backend/crates/data/migrations/0001_InitialSchema.sql` changed in place (`usage_events` and its indexes). An existing local `development` database applied the earlier text, so its checksum no longer matches and the migration must be recreated.

- **Check:** With explicit user consent, run `./db.sh drop development` (it deletes the local development data), start the infrastructure or stack with `./compose.sh up development`, and run `cargo serve` in `backend/`. Confirm `GET https://axongw.local:44410/ready` answers ready and the `providers` table holds the 8 synced providers (`abacus`, `cerebras`, `custom`, `deepseek`, `fireworks`, `groq`, `mistral`, `together`).
- **Why an agent cannot:** It deletes the local development database, so the repository rules require the user's explicit consent before `db drop`.
- **Trigger:** G5 exit, or the first server start of this branch against an existing local `development` database.

## 2. OpenCode on a real key (and a live request recording)

The G5 exit criterion: OpenCode works through axon on a real key.

- **Check:** Configure OpenCode (a pinned version) against `https://axongw.local:44410/v1` with a gateway token and a real Groq or generic-preset key. Verify `GET /v1/models` lists the owner's models, then run one streamed chat turn and one tool-calling turn. Confirm the `X-Gateway-Provider` and `X-Gateway-Model` response headers, and that `usage_events` records the calls with outcomes and token counts and no prompt, answer or key content.
- **Recording:** While OpenCode runs against the server (or a local capture server), save the request bodies it sends and compare them with the scrubbed fixtures in `backend/crates/api/tests/fixtures/opencode/` (`basic_chat.json`, `tool_roundtrip.json`, `multimodal_vision.json`). Those fixtures were written from OpenCode's source because the agent could not run `npx --yes opencode-ai` here (the auto mode classifier blocked fetching and running the package). Correct the fixtures and the `Client traffic` notes in Contract 05 if the live requests differ.
- **Why an agent cannot:** It needs the user's real provider key and account, and running the pinned OpenCode package was blocked by auto mode.
- **Trigger:** G5 exit.

## 3. Fallback on a rate-limited first step

The G5 exit criterion: OpenCode falls back when the first step is rate-limited.

- **Check:** Create an alias whose first step points at a rate-limited or failing endpoint and whose second step uses a real key. Run OpenCode against the alias and confirm the turn succeeds through the second step, the response carries `X-Gateway-Attempts` naming the first step and its outcome, and the `usage_events` row records `steps_tried = 2`.
- **Why an agent cannot:** It needs real provider keys and a real rate limit or failing upstream account.
- **Trigger:** G5 exit.

## Verification on 2027-01-02 (b82ee01 with fixture corrections)

- **Item 1 before the reset.** Doctor reported a
  migration 1 checksum mismatch. The existing data was preserved. A disposable database
  on the same development Postgres instance migrated on startup with the server built
  from this revision. The HTTPS readiness probe returned `{"status":"ok"}`.
  The providers table contained exactly abacus, cerebras, custom, deepseek, fireworks,
  groq, mistral and together.
- **Item 2 passed.** The isolated server used API key authentication. Axon validated
  the DeepSeek credential and the gateway token listed 12 models. OpenCode v2.7.0
  streamed a short answer and used the read tool to return the contents of a synthetic
  file. A loopback recorder forwarded the chat bodies to the HTTPS gateway and saw
  `X-Gateway-Provider: deepseek` and `X-Gateway-Model: deepseek-v4-flash` on all
  three responses. The successful usage rows recorded 847/2, 855/53 and 934/2
  input/output tokens. All counts came from the provider.
- **Recording passed.** Separate loopback captures with a simulated upstream covered
  basic chat, a successful read tool round trip and a one-pixel image. Updated all
  three scrubbed fixtures, their assertions and Contract 05. All 353 axon-api and
  axon-data tests passed before the fixture edits. All 26 focused Chat Completions tests
  passed afterward, including the revised fixtures and a separate regression test
  for explicit options and assistant history. Workspace formatting and axon-api
  test Clippy checks passed.
- **Item 3 passed.** The first step used a local HTTPS endpoint allowed only on its
  temporary port for this server process. It returned HTTP 429. OpenCode got the
  expected answer from DeepSeek and the recorder saw
  `X-Gateway-Attempts: custom/limited;429` and the same provider and model headers.
  OpenCode also succeeded directly against `https://axongw.local:44410/v1` with
  the alias. Both usage rows had `steps_tried = 2`, outcome `succeeded` and
  provider counts of 843/48 and 841/2. The 17 usage columns held identifiers,
  routing and metrics. None of the five rows matched the test content or key markers.
- **Cleanup.** Removed the test route and both temporary credential records,
  revoked the gateway token and removed the disposable database. The original
  development database remains in place.

## Development database after the reset (2027-01-02, b82ee01)

**Item 1 passed.** The operator reset the development database. Doctor confirmed
the migration table was absent before startup. Running `cargo serve` applied
migration 1 and all 16 doctor checks passed, including the checksum. The trusted
HTTPS readiness endpoint returned `{"status":"ok"}` and auth configuration
reported `oidc`. The development database contained exactly the eight expected
provider IDs listed above and an empty `usage_events` table. This completes G5.
