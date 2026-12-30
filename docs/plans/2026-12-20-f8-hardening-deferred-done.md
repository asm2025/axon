# F8 deferred work

## `axon-http`: a body limit per call for provider responses

- **Issue:** F8 bounded every outbound body to `MAX_BODY_BYTES` (1 MiB) in `read_bytes`, `read_json` and `read_text` (`crates/http/src/body.rs`), with no way for a caller to choose another limit. Every current caller fits: identity provider documents and token answers are small, `/api/v1` pages are capped at 100 rows, and a user holds at most 50 gateway tokens. Upstream provider responses (model completions, embeddings, file downloads) can be larger, and streamed ones should not be buffered at all, so those callers cannot use the shared readers as they are.
- **Why not now:** no caller needs another limit yet, and the right shape (a limit argument, a per-client option, or a streaming reader) depends on how contract 05 proxies provider calls. Adding an API without a consumer would guess at it.
- **Trigger:** the first plan of contract 05 (provider calls through `axon-http`), when a response body can exceed 1 MiB or must be streamed. Keep the 1 MiB default for identity provider and `/api/v1` answers.

- **Resolved:** by G1 Task 1 (`read_bytes_limit`, `read_text_limit`, `read_json_limit`, and `BodyStream`, keeping the 1 MiB default on `read_bytes`, `read_text`, and `read_json`).
