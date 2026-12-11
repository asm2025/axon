The Providers view: the priority-ordered fallback chain for a model alias, each provider's health, rate-limit usage and latency, and the Kaggle T4 session.

**The consumer provides:** the chain from `/api/v1/providers` (priority, provider id, model, health, circuit state, rate-limit window and remaining quota, p50 latency) and the live serving provider.

- Order is priority; the row that served the latest request gets `accent-soft` and a ◆ Serving status.
- Health uses `ax-status` with the cause and its metadata (reset time, error count). Rate limits show the window in `metric` text and an `ax-meter`; at 100% the meter turns `warning`.
- Skipped providers (circuit open, no Kaggle session) stay in the list with their status; nothing is hidden.
- The Kaggle panel shows session state (○ No session, ▲ Warming, ● Active), quota and cold-start time, with Start/Stop session as a secondary action.
