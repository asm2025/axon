The encrypted key vault: one row per stored provider credential, masked, with owner, rotation age and validity.

**The consumer provides:** key records from `/api/v1/keys` — provider id, display name, masked prefix and last four characters (never the secret), owner, rotation date and the last validation result.

- Keys are always masked (`gsk_••••••••3f9a`) in `ax-mono`. There is no reveal control.
- Validity uses `ax-status`: ● Valid, ▲ Rotate soon (past the rotation policy), ✕ Auth failed (the provider rejected it).
- Row actions are ghost buttons (Rotate); Revoke lives in the row's detail view as a `danger` button with a confirm dialog naming the key.
- Members see only their own `owner_id` keys; admins see all, grouped by owner.
