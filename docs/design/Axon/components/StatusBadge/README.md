Status labels for provider health, Kaggle sessions, audit results and environments — always a glyph, a word and a colour together.

**The consumer provides:** the state (`data-s`: `serving`, `ok`, `warn`, `down`, `idle`), the word, and optional metadata in `ax-status__meta` (reset time, error count, quota).

- `ax-status` — inline status. Glyphs come from CSS: ◆ serving, ● healthy, ▲ rate-limited/degraded/warming, ✕ down/circuit open, ○ idle/cold/disabled.
- `ax-chip--provider` — the provider/model that served a response, read from `X-Gateway-Provider` and `X-Gateway-Model`. Add `ax-chip--serving` for the live route.
- `ax-chip` — environment (`development`, `qa`, `production`); production adds a `warning` ▲.

**Do** state the exact cause in the word ("Rate-limited", "Circuit open", "Auth failed"). **Don't** use a coloured dot alone, or `accent` for anything but the serving route.
