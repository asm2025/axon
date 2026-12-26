The chat workspace: a transcript column capped at `chat-measure`, the streaming answer, its route, and the composer.

**The consumer provides:** the message list, the stream from `POST /v1/chat/completions` (SSE), the response headers `X-Gateway-Provider` and `X-Gateway-Model`, usage (tokens, time to first token, tokens per second) and any pre-commit retries the router reports.

- User turns sit on `raised` in `body-lg`; assistant turns are plain `body-lg` on the ground, labelled with the 14px mark.
- While streaming, an `accent` caret trails the text. The provider chip (`ax-chip--provider ax-chip--serving`) and the metrics row appear when the stream ends; the chip text is `provider/model` from the headers.
- Fallbacks happen before the first chunk, so show them once, above the answer, as an `ax-route` line: failed hops in `danger` with ✕ and the status code, the serving hop in `accent` with ◆.
- The composer has a `line-strong` border that turns `accent` on focus, shows the active fallback chain, and swaps Send for Stop while streaming.
- Code blocks use `ax-code`; keywords may take `accent`, comments `ink-faint` — no full syntax-theme rainbow.
