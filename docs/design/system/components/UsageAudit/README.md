Usage and audit: headline metrics, requests by provider, and the audit timeline.

**The consumer provides:** aggregates from `/api/v1/usage` for the selected range (requests, tokens in/out, fallback rate, error rate, per-provider counts) and, for admins, events from `/api/v1/admin/audit` (time, kind, subject, actor, status code).

- Headline numbers in `metric-lg`, deltas and breakdowns in `metric`, all tabular. Stats sit between two `line` rules, not in cards.
- The bar list is sorted by volume; only the top provider takes `accent`, the rest `ink-muted`. Values right-aligned.
- Timeline rows: time in mono, a status glyph in its status color, the event kind as an identifier (`circuit.opened`, `key.rotated`), and one line of detail with request ids and actors. Newest first.
- Range is a segmented control (1h, 24h, 7d, 30d).
