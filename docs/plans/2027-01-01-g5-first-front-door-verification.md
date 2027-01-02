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
