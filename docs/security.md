# Security

This guide describes the trust boundary, how every credential is handled, the limits that protect the service, and the risks the foundation accepts. Where a rule is defined by a contract, the section links to it.

## Trust boundary

axon trusts these inputs:

- The configured identity provider and the discovery document and JWKS it serves, after the checks in [02. Foundation](contracts/02.%20Foundation.md#axon-auth): the issuer must match the configured one, a provider reached over `https` may name only `https` endpoints, and every verification key must fit an allowed algorithm. Discovery answers are not trusted before those checks.
- The addresses listed in `server.trusted_proxies`. Only a connection whose peer is in that list may supply the client address through `X-Forwarded-For`.
- The database and the role axon connects as. The database owner creates or migrates the database at startup and holds the application data.
- The operator who holds the vault password and the secrets it protects.

axon never trusts:

- Request headers as authorization or identity. `Authorization`, `x-api-key`, `X-Forwarded-For` and every other header are parsed and checked on each request; no credential header value is echoed into a response or logged. The client-supplied `x-request-id` (sanitized to 1 to 64 characters from `[A-Za-z0-9._-]`) is the one echoed correlation value, and it is logged with the request span.
- The client address before the trusted-proxy walk. A peer outside `server.trusted_proxies` is the client whatever `X-Forwarded-For` says.
- An identity provider answer until the issuer and endpoint checks in [02. Foundation](contracts/02.%20Foundation.md#axon-auth) have passed, or a userinfo answer whose `sub` differs from the verified token's.

### Addresses set by users

`axon-http` defines the address rule that the provider clients apply. A `custom` provider base URL enforces it on save and edit. A base URL a user sets must be `https` (or `http` only when the written host is permitted) and must hold no username, password, query or fragment. Every request a client sends under the rule must be `https` (or `http` only when the written host is permitted) and hold no username, password or fragment; a query is allowed because the provider code builds it. Loopback, private, link-local, shared, multicast, documentation and other non-public IPv4 and IPv6 ranges are refused, including IPv4 addresses embedded in IPv6. The rule is checked before sending against an IP address written in the URL, and at connect time against every address a hostname resolves to; a name with any disallowed address is refused, and a name that changes its address later is checked again on the next connection. Redirects stay on the same origin.

`gateway.allowed_private_hosts` lists hosts an operator permits. An entry is a hostname, an IP address or a CIDR; a hostname or an IP address may carry a `:port`, a CIDR may not. Hostnames and entries with a port match only the host as written in the URL; a trailing dot is a different written host and does not match an entry. An entry with a port permits that port alone, and a hostname listed only with ports is refused on every other port. An IP address without a port and a CIDR also match the address a hostname resolves to. `http` is allowed only when the host written in the URL is itself permitted, never because of an address it resolves to. The address-policy options turn the system proxy off by default; `HttpOptions::new` keeps it on for the older callers.

Operator advice:

- List only private hosts, and public hosts that speak plain `http`. A public `https` host needs no entry on any port. An entry with a port lets users reach that port alone; a bare hostname, an IP address without a port, or a CIDR lets them reach every port.
- Leave `gateway.use_system_proxy` off unless the network requires it. When it does, set the proxy by IP address and do not list it. If it has only a hostname, list it with its port; the resolver cannot see the proxy's port, so any entry for that hostname lets the proxy connection through, while user URLs to the host stay port-checked before sending.
- **Warning:** behind a proxy, axon cannot see the final address, so a hostname that resolves to a private address is not refused by axon. Configure the proxy itself to refuse loopback, private and link-local destinations, cloud metadata addresses included.

### Gateway front doors and usage data

- A provider's rejected message is included in `provider_rejected` only after it is cleaned: the key used by the call is removed wherever it appears (the router knows the opened secret), secret-looking text such as `sk-…`, `gsk_…`, `axk_…`, `Bearer …`, `key=…`, `api_key=…`, `token=…` and longer names with these endings, such as `access_token=…`, with the value quoted or not, becomes `[REDACTED]`, control characters become spaces, and the text is cut on a character boundary to 512 bytes plus `...`. It is never logged. A provider's error code and message inside a 200 stream after the first chunk are neither sent nor logged.
- A key's `settings` (the reasoning effort dictionaries) are stored as plain JSON in `provider_credentials.settings`. They are no place for secrets; axon never sends them to a provider except the effort value of the chosen level. Members of a team who are not owners do not see them.
- `usage_events` stores only metrics and ids: the times, token counts, `tokens_estimated`, `steps_tried`, the outcome and error code, and the requested, provider and model ids. Prompts, answers, tool arguments and keys never enter it. Rows are written asynchronously from a bounded queue that drains before the database pool closes on shutdown.

## Teams and administrators

A team keeps at least one active owner through its members' own actions: its last active owner cannot leave, be demoted, be removed or be deleted, except when the team goes back to the local user of `api_key` mode in `oidc` mode (below). Disabling a user is never refused because of a team, so it can leave a team without an active owner.

For a team without an active owner, and no other, an admin can see the team's name and its owners and active members (display name, email and role), make one of its active members an owner, make one of its owners a member again, or delete the team with everything it owns, except a team the local user of `api_key` mode owns: only an owner of that team can delete it, through `DELETE /api/v1/teams/{id}`. While the team has an active owner, all three actions are refused with 409 `conflict`.

An admin cannot add anyone to a team, themselves included, so these actions never open a team's private content to them. An admin who already is an active member of the team can make themselves its owner.

All three actions re-read the admin and the team's owners under the locks that a concurrent enabling or disabling also takes, and the audit log names the admin as the actor.

In a team without an active owner an admin can make an owner a member again, which undoes a promotion. This can leave the team with no owner at all, and the team then stays one without an active owner until an admin settles it.

After a switch from `api_key` to `oidc` mode, these rules hold for the teams of the local user:

- The local user does not count as an active owner in `oidc` mode, because it cannot sign in. A team it shares with OIDC users can therefore be one without an active owner, which an admin can hand to an active member.
- An admin cannot delete a team the local user owns. Only an OIDC owner of the team, who was invited into it, can delete it. An admin who is an active member of such a team can make themselves its owner first; the audit log names them for both steps.
- Nobody can make the local user an owner in `oidc` mode, so the teams it owns are those it created in `api_key` mode.
- When the last active OIDC member leaves such a team or is deleted, the team goes back to the local user and is reachable only in `api_key` mode.
- A team of the local user with no active OIDC member is never shown to an admin, and every action is refused for it.

## Credentials

### OIDC access tokens

Access tokens are signed JWTs minted by the configured identity provider. axon verifies each token against the cached JWKS and the rules of [02. Foundation](contracts/02.%20Foundation.md#axon-auth): the allowed asymmetric algorithms only (`alg: none` and HMAC are refused), the issuer after one-trailing-slash normalization, the audience from `auth.oidc.audiences`, `exp` and `nbf` with the configured leeway, and a non-empty subject. A token from the right issuer for another client is refused. An unknown `kid` triggers at most one JWKS refetch a minute, even under concurrent requests, so a hostile `kid` cannot force fetches or grow the key cache.

The server does not store access tokens. It keeps the verified principal in the in-memory principal cache for at most `auth.principal_cache_ttl`. Profile claims are copied to the user row on a cache miss; userinfo is asked only according to `auth.oidc.userinfo`, from the discovered endpoint, and its answer is used only when its `sub` equals the token's. Tokens are never logged, and a rejected bearer is logged only by its fixed reason, never its value.

### Gateway tokens

A gateway token is `axk_` followed by 43 base62 characters drawn uniformly from the operating system's CSPRNG by rejection sampling, giving every token the same length and about 256 bits of entropy. The plain token is shown once, at creation. The server stores only its SHA-256 hash, its visible prefix (`axk_` and the next 8 characters), its owner, name, optional expiry and last-use time, and a revocation time. A user may hold at most 50 live tokens.

Every request looks the token up by its hash in the database. Nothing caches a token itself, so a revoked or expired token fails on its next use and a disabled owner's tokens fail once the principal changes reach the process (see [Principal cache window](#principal-cache-window)). Gateway tokens work on `/v1` through `Authorization: Bearer` or `x-api-key`; on `/api/v1` they answer 403 `gateway_token_not_allowed` in `oidc` mode and 401 `unauthenticated` in `api_key` mode. A token whose owner belongs to the other authentication mode is refused. Tokens and their hashes never reach logs, errors, audit rows or `Debug` output.

A token has exactly one immutable owner, chosen at creation: the user's personal owner, or one team the user belongs to. Team tokens carry a nullable `team_id` with the composite foreign key `(team_id, user_id) REFERENCES team_members (team_id, user_id) ON DELETE CASCADE`, so PostgreSQL checks membership at insert time and permanently deletes a member's team tokens when the member leaves, is removed, is deleted, or the team is deleted; joining the team again never restores them. Leaving or removal records one `gateway_token_revoked` audit row per live team token in the same transaction, with the leaving user or removing owner as actor, coordinated with team-token creation under the team lock so neither a live token nor its event is missed. Team owners never see a member's tokens; removing the member ends them. Personal and team tokens count together toward the 50-token cap. Any request that carries both a gateway token and `X-Axon-Owner` is refused with 400 `header_not_allowed`, even when both name the same owner, so a leaked token reaches one owner and no other.

### Gateway owners

A gateway call runs as one actor for one owner. A gateway token fixes its owner; without a team it is the user's personal owner, and with one it is that team. On `/v1/*`, an OIDC access token or the local key selects the owner through `X-Axon-Owner`: omitted, it is the caller's personal owner; the caller's own user id is their personal owner; a team id is accepted only while the caller is an owner or member of that team, and membership is read on every request. Malformed, empty, non-UTF-8 or repeated header values are 400 `bad_request`. A team the caller does not belong to (including for an active admin), another user's id, and an unknown id all return 404 `not_found`, so the answer does not reveal whether the team exists. The header is ignored on `/api/v1/*`, where teams are named in the route. Only an `active` member can create a team token; a non-member gets 404 `not_found` ([05. Gateway and providers](contracts/05.%20Gateway%20and%20providers.md#owners-on-the-gateway)).

### Local key

In `api_key` mode the local key is `auth.api_key`, a secret of the gateway-token shape (`axk_` plus 43 base62 characters). Configuration validation refuses a malformed key, and the server refuses to start without a valid one.

The key is compared in constant time against the presented credential after trimming, and only when the setting itself has the gateway-token shape, so an empty or malformed setting matches nothing, not even an empty bearer. A match acts as the synthetic local user (`issuer = "axon:api_key"`, `subject = "local"`), which startup upserts as an active admin. That issuer cannot be configured for a real identity provider: configuration validation accepts only `http` or `https` issuer URLs. The key is kept in the vault or a secret environment variable, never in a source file, and is redacted in configuration dumps, logs, errors and `Debug` output.

After `oidc` to `api_key`, no earlier user's access token or gateway token works. After `api_key` to `oidc`, the local user's gateway tokens are refused and bootstrap can grant a real admin. Admin counts never include the tombstone user, and include the local user only in `api_key` mode.

### Invite codes

An invite code is `axi_` followed by 33 base62 characters drawn like a gateway token's, about 196 bits of entropy. Only its SHA-256 hash is stored; the plain code appears once in the creation response and is accepted only by its hash. An invite is open for 7 days, single use, and optionally restricted to one email address. A restricted invite requires the redeemer's stored email to match, case-insensitively on the whole address, with `email_verified = true`.

Every refusal of invalid input (unknown, malformed, expired, used, revoked, another email or an unverified email) answers the same 422 `invite_invalid` problem, and both `inspect` and `redeem` are rate-limited like provisioning. A pending user who redeems a code joins the team and stays pending; a disabled user cannot redeem. An invite never grants approval. When an owner leaves, is removed, is demoted or is deleted, the open invites that owner created for the team are revoked in the same transaction. Codes and their hashes never reach logs, errors or `Debug` output.

### Refresh tokens in `axon-client`

`axon-client` stores a signed-in session in the caller's `TokenStore`. A stored OIDC session holds the issuer, the access token, its expiry and the refresh token; it holds no ID token and no client secret. A local session holds only the local key. Implementations must keep the stored session, including the refresh token, in the operating system's secret store (the CLI's keyring, the app's platform secure storage) and keep the refresh lock outside it (a file lock for the CLI and desktop, an in-process lock on mobile). The one exception is the CLI's owner-only file, written only when the user asks for it with `axon login --insecure-file-store`: it holds the same session (issuer, access token, expiry and refresh token, or the local key), is mode `0600` inside a `0700` directory on Unix, the user has to ask for it, every command that opens it warns, and on Windows it relies on the permissions of the user's profile folder.

Each refresh token is presented once. The session serializes refreshes inside the process and takes the store's exclusive lock across processes, reloads the store under the lock, and adopts a session another process already rotated when its access token is still fresh. Sign-in and sign-out take the same lock, so a refresh in flight cannot overwrite either. A refresh token is sent only to the token endpoint and the revocation endpoint of the issuer that minted it. The access token is sent only to the base URL's origin, and no request follows a redirect to another origin. A refused refresh clears the store; a refresh that fails without a refusal keeps the session for the next call. Sign-out clears the store first and then revokes the refresh token best effort; a replaced session is not revoked, because revoking it could end the new session at the identity provider. A sign-in that the server refuses or whose tokens cannot be saved revokes its own new refresh token.

`axon-client` accepts `https` URLs, or `http` only for `localhost` and loopback IP addresses, and refuses credentials, a query or a fragment in a base URL. Every issuer and endpoint from discovery and every device-flow verification URI passes the same check. Token values never reach logs or errors, and error bodies are never quoted by decoders.

### Provider keys

`provider_credentials` holds each owner's provider keys. The secret is sealed with `axon-crypto` envelope encryption under the master key, and its associated data binds it to its table, column and row id, so a sealed secret copied to another row fails to open. The secret is opened only for one call or one check, in the API process, and dropped after it; no route returns it. The secret is nullable for providers that take none: a keyless `custom` endpoint still stores a row for its base URL, and `aihorde` records notice acceptance there.

A hint (the first and last four characters of the secret) is stored only when the secret has at least 20 characters; shorter secrets get no hint, because a hint would give too much away. Hints are redacted in `Debug` output, logs, errors and audit rows, like the secrets themselves.

A key's status is `valid`, `auth_failed` or `unchecked`. Saving or rotating checks the key against the provider: a refused key is 422 `validation_failed` and is not saved, while an unreachable provider saves it as `unchecked`. The provider refusing a later call with 401 or 403 sets `auth_failed`, and the router skips the key until it is rotated or checked again. Of two overlapping checks the one that started last counts: an older one that ends later is 409 `conflict` and changes nothing.

Each owner and provider has one default key, the first key saved; the owner can change which key is the default, and deleting the default promotes the oldest remaining key. `PATCH /keys/{key_id}` requires the secret again when it changes the base URL of a `custom` key that holds a secret, and rejects a secret without a new base URL; replacing a secret is `rotate`. A provider with a notice requires `accept_notice: true` before a key is saved, and a `personal_only` provider refuses a team key with 403 `forbidden`.

Every team member sees the team's keys as label, provider, hint and status; the non-secret fields are `null` for a member who is not an owner, because a base URL can carry a token in its path. Only team owners see those fields, and add, rotate, check or delete them. An admin has no view of another owner's keys. Deleting a key is never refused, because a leaked key must be easy to remove. The audit events `provider_key_created`, `provider_key_rotated`, `provider_key_deleted`, `provider_enabled` and `provider_disabled` carry ids and the provider name only, never a label, a hint or a secret.

### Master keys

`crypto.keys` holds versioned envelope master keys: `v<N>:<base64 of 32 bytes>` entries, one of which is required in every environment. The highest version seals new values; every listed version can open existing ones. Each sealed value gets a fresh 256-bit data key, encrypted under the master key with AES-256-GCM; the value itself is encrypted with the data key. The stored blob carries the format and key version, and associated data binds it to its table, column and row id, so a sealed value copied to another row fails to open.

Rotation: add the new key version in front and keep every older one. The worker task `secrets_rewrap` re-wraps stored values under the newest version in batches and reports `rewrapped`, `failed`, `remaining` and the current `key_version` on each tick. An older version can be removed only once a tick that started after every process got the new key logs `remaining=0` with the new `key_version`, and no backup made before that point is kept: such a backup still holds values under the older version, and restoring it needs that version back in `crypto.keys`. Removing one early makes its values unreadable for good. The steps are in [Rotating secrets](deployment.md#rotating-secrets). Master keys are `SecretString` values, opened plaintext is zeroized on drop, and neither the keys nor opened values appear in logs, errors, configuration dumps or `Debug` output.

### Database credentials

`database.url` is configuration and must not carry credentials. `database.username` and `database.password` are secrets, supplied from the vault through secret environment variables or `__FILE` variants and deserialized as `SecretString`. The connection pool is built inside `axon-data`; the password is never logged, included in an error message or printed in a configuration dump. The database owner role creates or migrates the database at startup, so it holds the privileges of the application data.

### Vault

The vault archive is AES-256 with encrypted file names. A leaked value is rotated by changing that value in the extracted file and packing again. A leaked vault password exposes every committed version of the archive, including secrets already rotated out of the current one, so rotate every secret, then run `./vault.sh pack --new-password`.

### Database backups

Database backups are unencrypted user data, written with owner-only permissions. Delete them when done; keep any off-host copy in encrypted storage.

### Development CA

The development CA's private key in `docker/shared/nginx/certs/` can sign a certificate for any host that a machine trusting the CA will accept. Each machine makes its own; never share or reuse the key, and remove the CA from the trust store when the machine stops being used for development.

## Limits

Three token-bucket rate limits, configured under `rate_limit`, protect the API. Each is per process (see [Rate limits are per process](#rate-limits-are-per-process)).

- The per-IP limit wraps `/api/v1`, `/v1`, `/api/openapi.json` and `/docs` before any credential is checked, so invalid credentials cannot force database lookups at will. IPv4 clients are keyed by address; IPv6 clients by their `/64`. Limiter state is pruned once a minute so keys whose quota replenished are forgotten.
- The provisioning limit is keyed by client address and wraps both invite routes and the sign-in path that would provision a new user. It runs before any insert; an invite request admitted by the layer is not charged a second time. Known users whose principal merely left the cache are not gated.
- The per-user limit runs after authentication, keyed by user id, so an authenticated client cannot spread work across IP addresses.

A refusal is 429 `rate_limited` with `Retry-After`. It carries the CORS and security headers a browser needs, and `Retry-After` and `x-request-id` are exposed to browser scripts.

`/health` and `/ready` are not rate limited: container probes share one address, and limiting them would make every replica fail its probes together. `/ready` keeps its answer for about one second and runs one check at a time, so a flood of probes takes at most one pool connection a second and reports readiness, not a hidden fault.

Request size and time are bounded as follows:

- `/api/v1` bodies are limited to 64 KiB; a larger body is 413 `payload_too_large`. `/v1` front doors bring their own limits in contract 05.
- `/api/v1` handlers and body reads are limited to 30 seconds; a slower request is 504 `request_timeout`.
- The first request of a connection must arrive within 30 seconds. HTTP/1 request heads must arrive within 30 seconds and stay within hyper's default 100 header fields and 8 KiB + 4,096 × 100 byte read buffer. HTTP/2 header lists are limited to 64 KiB and hyper's default stream limit. For HTTP/2 streams after the first request, the server does not bound how long a client may take to send its headers; the header-list and stream limits bound memory, and a deployment's reverse proxy bounds slow HTTP/2 clients.
- During shutdown, in-flight requests and slow body reads are given at most `server.shutdown_timeout`, then the connections are cut.
- The number of concurrent connections is not capped by hyper or axum. The operating system's descriptor limit and, in deployment, the reverse proxy bound it; the API relies on the reverse proxy for connection limits and rate limiting in front of the process.
- Outbound HTTP reads bodies with a per-call limit, 1 MiB by default for identity provider and `/api/v1` answers; a larger response is a typed permanent error. Contract 05 adds per-call body limits, streamed bodies through `BodyStream`, and an SSE parser with a byte cap per event (1 MiB by default).
- CORS allows only the configured origins (or the origin of `server.web_url`), sends no `Access-Control-Allow-Credentials`, and never echoes a wildcard or `null` origin. Configuration validation refuses a wildcard origin.

## Accepted risks

### Principal cache window

**Risk:** a disabled user can keep access on an API process whose `LISTEN` connection for user changes has dropped, for up to `auth.principal_cache_ttl` (default 5 minutes), because the principal cache on that process has not heard the eviction.

**Why it is accepted:** contract 02 deliberately keeps the principal cache in memory and evicts it through PostgreSQL notifications; checking the database on every authenticated request would defeat the cache. The cache clears on a lost connection, on a failed reconnection and on reconnect, and entries never outlive the TTL.

**Mitigation:** every status, role and deletion change sends `pg_notify` in its transaction; the listener evicts the user from both cache views on every process; a lost or failed connection clears the whole cache; `/ready` reports the listener as down once its task stops; admin and team writes, invite changes, token creation, provider key writes and the admin provider toggle re-read the acting user inside their transaction. Read paths and `Tokens::revoke`, whose one update touches only the caller's own token row, check the cached principal alone.

**Contract that would change it:** [02. Foundation](contracts/02.%20Foundation.md#axon-auth), by requiring a synchronous database check per request or a shared cache.

### IdP outage

**Risk:** while the identity provider is unreachable, nobody can sign in, and the JWKS refreshes fail. Access tokens issued before the outage continue to work until they expire, because the verifier keeps the last loaded keys.

**Why it is accepted:** contract 02 accepts cached keys and a bounded outage window so that already-issued access tokens keep working; refusing all tokens as soon as the provider is unreachable would fail closed for every user. `api_key` mode does not use the identity provider and is unaffected.

**Mitigation:** the verifier retries background refreshes with backoff up to one minute and keeps the old keys; a sign-in or userinfo call during the outage fails with a typed error and does not clear a stored profile; `/ready` reports readiness from the database and loaded keys.

**Contract that would change it:** [02. Foundation](contracts/02.%20Foundation.md#risks-and-checks-at-phase-start), by requiring a token introspection call or a short hard token lifetime.

### A JWT outlives a deleted account

**Risk:** an access token issued before an account is deleted continues to verify after deletion. If the deleted user signs in again with that still-valid token, axon provisions a new user for the same `(issuer, subject)`, starting as `pending`.

**Why it is accepted:** access tokens are stateless JWTs verified locally against the issuer's keys; axon cannot revoke them at the identity provider, and contract 01 defines deleting as not banning. The deleted account's gateway tokens are deleted and its rows move to the tombstone user, but the subject may return as a new pending user.

**Mitigation:** a returning deleted user starts `pending`, can reach only `/me` and the invite routes, and must be approved by an admin; disabling is what keeps someone out. Deleting a user evicts them from the principal cache.

**Contract that would change it:** [01. Vision and architecture](contracts/01.%20Vision%20and%20architecture.md#user-deletion), by introducing token revocation or IdP-side session termination.

### Rate limits are per process

**Risk:** the three rate limits are in-memory token buckets in each API process. Running several API replicas multiplies every limit by the number of replicas, and a restart resets the counters.

**Why it is accepted:** the foundation runs one API process per deployment, and contract 02 defines in-process `tower_governor` limiters. A shared limiter would add a datastore dependency outside contract 02.

**Mitigation:** the reverse proxy in front of the API can enforce its own per-client limits; the provisioning gate and invite routes share one limiter within a process, and per-user limits still key on the authenticated user.

**Contract that would change it:** a contract that introduces multi-replica API deployments or a shared rate-limit store (03/05).

### One vault password for every environment

**Risk:** one 7-Zip archive and one password hold the secrets of `development`, `qa` and `production`, so whoever can unpack the archive for one environment also holds the others' secrets and every environment's files are extracted together.

**Why it is accepted:** contract 03 records this as an accepted risk for a personal-first project; the vault is organized by environment, and the password is shared out of band, never committed and never in CI.

**Mitigation:** the archive is AES-256 with encrypted file names; scripts never print secret values and never pass passwords on a command line; a deployment that needs the environments separated keeps production's secrets outside the archive.

**Contract that would change it:** [03. Infrastructure and tooling](contracts/03.%20Infrastructure%20and%20tooling.md), by requiring one vault and password per environment.
