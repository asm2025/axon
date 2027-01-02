# Deployment

How to run axon in `qa` and `production`, with Docker Compose or without it: the processes, the host preparation, auth modes, identity providers, database privileges, backups, upgrades and key rotation. [Configuration](configuration.md) lists every setting and variable; [Operator scripts](scripts.md) lists every script command.

## What runs

The qa and production overlays (`docker/docker-compose.qa.yml` and `docker/docker-compose.production.yml`, merged with `docker/docker-compose.yml` by `./compose.sh` or `./compose.ps1`) run four containers:

- `axon-postgres`: PostgreSQL 18 with the `axon` database.
- `axon-api`: the server in role `api`, serving HTTP.
- `axon-worker`: the server in role `worker`, running periodic tasks.
- `axon-web`: the static web client on nginx.

Only two ports are published, both on loopback: the API on `127.0.0.1:8080` and the web app on `127.0.0.1:8082`. The worker publishes no port. The stack publishes no database port, terminates no TLS, and bundles no identity provider: an external reverse proxy terminates TLS in front of both loopback ports, and the API and worker reach the database over the private `axon-net` bridge. Container names are shared across environments (`axon-postgres`, `axon-api`, `axon-worker`, `axon-web`), so one Docker host runs one environment at a time.

## Prepare the host

You need Docker with Compose, 7-Zip (for the vault), and a checkout of the repository.

1. Unpack the vault with `./vault.sh unpack` (or `./vault.ps1 unpack`). It extracts every environment, not only the one being deployed; see the accepted risk for [one vault password for every environment](security.md#one-vault-password-for-every-environment).
2. Copy `docker/.env.example` to `docker/.env` and fill in the non-secret settings for the environment. Secrets do not go there; they stay in `!ref/vault/<env>/` and reach the containers through `env_file:`. Compose refuses to resolve the files until every required setting is present.
3. Check the deployment variables and vault completeness with `./doctor.sh check <env>` (or `./doctor.ps1 check <env>`). Any `FAIL` row names its fix.

## qa

```bash
./compose.sh build qa
./compose.sh up qa
curl http://127.0.0.1:8080/ready
```

`build qa` builds `axon-server:qa` and `axon-web:qa` and tags them with the version and the Git commit as well. `up qa` never builds an image: it passes `--no-build` and uses the images already present. `curl` answering from `/ready` means the API is ready.

## Production

Pin `AXON_SERVER_IMAGE` and `AXON_WEB_IMAGE` in `docker/.env` to a clean `<git-sha>` tag (without `-dirty`) or a registry digest, for example `ghcr.io/org/axon-server@sha256:…`. Move the images to the deployment host with a registry, or with `docker save` and `docker load`. Then start the stack:

```bash
./compose.sh up production
```

`up` never builds outside development. Never pin the local `<version>` tag: the version does not change between releases, so the next `build qa` moves it and `up production` on the same host would run an image nobody promoted. Never run `build production` on a deployment host: it moves the tag named by `AXON_SERVER_IMAGE` and `AXON_WEB_IMAGE` to whatever is checked out, whatever the pin says. To reproduce production on a laptop, name the images `:local` first.

## Auth modes

- **`oidc` (default):** set `AXON__AUTH__MODE=oidc` (or leave it unset). It requires `AXON__AUTH__OIDC__ISSUER`, `AXON__AUTH__OIDC__AUDIENCES`, and at least one of `AXON__AUTH__OIDC__WEB_CLIENT_ID`, `AXON__AUTH__OIDC__APP_CLIENT_ID` and `AXON__AUTH__OIDC__CLI_CLIENT_ID`, plus an external identity provider configured as described below. For web sign-in, also set `AXON_WEB_IDP_ORIGIN` to the identity provider's origin (such as `https://id.example.com`) whenever it differs from the API's origin: Compose accepts a blank value, but the web container's CSP then blocks the browser's requests to the provider. Users are provisioned by `(issuer, sub)` and start `pending` unless the bootstrap rule admits them.
- **`api_key`:** set `AXON__AUTH__MODE=api_key` and put `AXON__AUTH__API_KEY` in the environment's vault `axon.env` (`axk_` followed by 43 base62 characters). One synthetic `active` `admin` user `(issuer = "axon:api_key", sub = "local")` uses the key on every route. No identity provider is needed; leave `AXON_WEB_IDP_ORIGIN` blank so the web container's CSP does not allow an IdP origin. OIDC settings are ignored, and startup warns when `auth.oidc.issuer` is set.
- **Changing the mode:** users of the other mode stay in the database but cannot sign in. In `oidc` mode the synthetic local user cannot sign in and is left out of admin counts, so bootstrap applies again; in `api_key` mode no OIDC user can sign in. After `oidc` to `api_key`, no earlier user's access token or gateway token works, and after `api_key` to `oidc` the local user's gateway tokens are refused and bootstrap can grant a real admin. Content owned by the local user stays with it and is reachable only in `api_key` mode; switching never moves ownership. Before a switch from `api_key` to `oidc`, nothing needs to be done for shared teams. After it, an admin makes an active member the owner of each team of the local user that has active OIDC members but no active OIDC owner; these teams are in the list of teams without an active owner. An admin cannot delete them. A gateway token works only while its owner can sign in: in `api_key` mode only the local user's tokens, in `oidc` mode only those of OIDC users.

## First admin

Set one of `AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL` or `AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT` in `docker/.env` (the overlays pass both). The rule is applied only while no active admin exists, under a Postgres advisory lock, and is reapplied on a pending user's later request. `admin_email` matches case-insensitively on the whole address and requires `email_verified = true` from the identity provider. `qa` and `production` in `oidc` mode refuse to start when no active admin exists and neither bootstrap setting is set. Both settings may be blank once an admin exists. In `api_key` mode the synthetic local user is upserted as an `active` `admin` at startup, so no bootstrap rule is needed.

## Reverse proxy

Run axon behind a reverse proxy that terminates TLS for the public API and adds HSTS. The proxy must pass request bodies on `DELETE`: `DELETE /api/v1/me` carries `confirm_display_name`, and `DELETE /api/v1/teams/{id}` and `DELETE /api/v1/admin/teams/{id}` carry `confirm_name`. Caddy and nginx pass `DELETE` bodies by default; a proxy that drops or refuses them breaks account and team deletion.

A minimal Caddy site for the published API port:

```caddyfile
api.example.com {
    reverse_proxy 127.0.0.1:8080
    header Strict-Transport-Security "max-age=31536000; includeSubDomains"
}
```

A second Caddy site for the web app on the published web port:

```caddyfile
app.example.com {
    reverse_proxy 127.0.0.1:8082
    header Strict-Transport-Security "max-age=31536000; includeSubDomains"
}
```

Replace the host names and upstream addresses with the deployment's `server.public_url` and `server.web_url` origins and the addresses of the axon listeners. The proxy is also the right place for connection limits and any per-client limits that should apply across restarts.

For `/v1/`, the proxy must let axon answer and stream itself. Disable response buffering (`flush_interval -1` in Caddy, `proxy_buffering off` in nginx), pass request bodies on as they arrive (the default of Caddy; `proxy_request_buffering off` and `client_body_timeout 130s` in nginx), and raise the body limit above `gateway.max_body_bytes` (default 32 MiB, e.g. `33m`) and the read timeout above `gateway.total_timeout` (default 15m, e.g. `930s`). The bundled nginx configuration in `docker/shared/nginx/app.conf` sets these on its `location /v1/` block. Otherwise the proxy's own error page or buffered silence reaches the client before axon's error, with its format `error` object and CORS headers.

## Trusted proxy address

`server.trusted_proxies` lists only the reverse proxy's address as axon sees it on the connection. Do not list client networks, private ranges or wildcards: a peer in that list can claim any client address in `X-Forwarded-For`, and the per-IP and provisioning rate limits and the forwarded client address in logs follow that claim. A peer not listed is treated as the client and its `X-Forwarded-For` header is ignored.

With Docker's published ports, a request through the proxy reaches the API container from Docker's bridge gateway rather than the proxy's own address, so the listed address is the `axon-net` gateway (for example `172.31.0.1/32`, the default in `docker/.env.example`). That is safe only while the published ports listen on loopback (`127.0.0.1:8080`); contract 03 requires that loopback binding so no host can reach the container port directly and spoof the gateway address. The reverse proxy itself connects to that loopback port.

## Identity provider

The configured issuer must serve an OIDC discovery document over `https` (the issuer must use `https` outside development), and axon accepts only asymmetrically signed JWT access tokens with one of the configured audiences (`auth.oidc.audiences`) using an allowed algorithm (`auth.oidc.algorithms`: `RS256`, `RS384`, `RS512`, `PS256`, `PS384`, `PS512`, `ES256`, `ES384` or `EdDSA`; `alg: none` and HMAC are refused). Register the web app and the app as public clients using the authorization code flow with PKCE `S256` and no client secret. Refresh tokens must rotate, and the `offline_access` scope must be available. The CLI uses the OAuth 2.0 device authorization grant. `email` and `email_verified` must be available as claims in the access token or through the userinfo endpoint; claim names are configurable under `auth.oidc.claims`, and `auth.oidc.userinfo` chooses when userinfo is asked.

Register these redirects:

| Client       | Redirect                                                                                          | Post-logout redirect                     |
| ------------ | ------------------------------------------------------------------------------------------------- | ---------------------------------------- |
| Web          | `<server.web_url>/auth/callback`; in qa also `<server.public_url>/docs/oauth2-redirect.html`      | `<server.web_url>`                       |
| App, desktop | `http://127.0.0.1/auth/callback`, any port                                                        | `http://127.0.0.1/auth/logout`, any port |
| App, mobile  | qa `io.github.asm2025.axon.qa:/auth/callback`; production `io.github.asm2025.axon:/auth/callback` | the same schemes with `:/auth/logout`    |
| CLI          | none, device grant                                                                                | none                                     |

`server.public_url` is the API's public URL, without a trailing slash. Swagger UI is served in `development` and `qa`; `/docs` is off in `production`, so production does not need the Swagger UI redirect. In development the app uses the `.dev` scheme (`io.github.asm2025.axon.dev:/auth/callback` and `:/auth/logout`), as `cargo xtask zitadel-bootstrap` sets it.

- **Zitadel:** create one project; its id is the audience. Add a user-agent app for the web, native apps for the app and the CLI, auth method "none" (PKCE, no secret), access token type JWT, and the device code grant on the CLI's app. `backend/xtask/src/zitadel.rs` is the working example of every setting and redirect.
- **Keycloak:** the issuer is `https://<host>/realms/<realm>`. Create three public clients. Set **PKCE method** to `S256` for web and app, and enable **OAuth 2.0 Device Authorization Grant** for the CLI. Add an Audience mapper that adds the configured audience to the access token, because Keycloak does not add the client itself. Turn on **Revoke Refresh Token** for rotation. Set **Valid Redirect URIs** and **Valid Post Logout Redirect URIs** from the table above. `offline_access` is an optional client scope by default. Keycloak documents any port for `http://127.0.0.1` without a path; try the path form (`http://127.0.0.1/auth/callback`) first, because the documentation does not say whether a path still allows any port.

## Database

The bundled Postgres runs as its superuser (`POSTGRES_USER` from `!ref/vault/<env>/postgres.env`) and owns the `axon` database. A managed Postgres needs a role that owns the `axon` database and, only if axon should create that database, the `CREATEDB` privilege. For example, with a placeholder password:

```sql
CREATE ROLE axon LOGIN PASSWORD '<replace-me>';
CREATE DATABASE axon OWNER axon;
```

When the database named by `database.url` is missing, the server creates it through the `postgres` maintenance database and reconnects. A role without `CREATEDB` gets the error and the server does not start. The compose files fix `AXON__DATABASE__URL` to `postgres://axon-postgres:5432/axon`, so a managed database means running the server without Compose.

## Without Compose

Build the server from `backend/`:

```bash
cargo build --locked --profile dist -p axon --no-default-features --features server
```

Install the binary and make sure the unit's service user and group exist (create them only if they do not exist yet):

```bash
sudo install -m 755 backend/target/dist/axon /usr/local/bin/axon
sudo groupadd --system axon
sudo useradd --system --gid axon --no-create-home --shell /usr/sbin/nologin axon
```

Copy the four committed TOML files (`default.toml`, `development.toml`, `qa.toml`, `production.toml`) to `/etc/axon` and set `AXON_CONFIG_DIR=/etc/axon`. Copy `deploy/env/<env>.env.example` to the git-ignored `deploy/env/<env>.env` and fill in the non-secret settings, and place it where `EnvironmentFile=` names it. Put the secrets in the file `AXON_SECRETS_FILE` names (for example `/etc/axon/axon.env`), readable by the service user only. A short systemd unit:

```ini
[Unit]
Description=axon
After=network-online.target
Wants=network-online.target

[Service]
User=axon
Group=axon
EnvironmentFile=/etc/axon/<env>.env
ExecStart=/usr/local/bin/axon serve
TimeoutStopSec=40
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

`TimeoutStopSec=40` stays above `server.shutdown_timeout` (default `30s`), so in-flight requests and worker ticks drain before systemd kills the process.

The web client is a static site. Serve it from its own origin, the one in `server.web_url`:

1. Build it from the repository root with `./js.sh install` and `./js.sh build`, and copy the contents of `web/dist/` to the web root.
2. Replace the copied `config.json`, which holds development values, with this deployment's:

   ```json
   { "API_BASE_URL": "https://api.example.com", "ENV": "production" }
   ```

   `API_BASE_URL` is the value of `server.public_url`, and `ENV` is `qa` or `production`.

3. For nginx, start from `docker/web/web.conf.template`, included inside the `http` block. Replace `@AXON_WEB_CONNECT_SRC@` with `'self'`, the API's origin and, when it differs, the identity provider's origin, separated by spaces. Set `root` to the web root and `listen` to `127.0.0.1:8082`, which the web site under [Reverse proxy](#reverse-proxy) expects.

Another web server must do what that template does: answer an unknown path with `index.html`, but a missing file under `/assets/` and a missing `/config.json` with `404`; cache only `/assets/` as immutable; and send the same `Content-Security-Policy`, `X-Content-Type-Options` and `Referrer-Policy` headers.

## Backups

`./db.sh backup <env>` writes a custom-format dump to `!ref/backups/axon-<env>-<UTC>.dump`. Move it off-host to encrypted storage and delete the local dump when done; a backup is unencrypted user data (see [Database backups](security.md#database-backups)). A backup is useless without the `crypto.keys` that sealed its stored values, so keep the vault with it. A key version that sealed values in a kept backup must stay available as long as that backup does.

To restore, stop every writer first, then restore in one transaction and start the stack again:

```bash
docker stop axon-api axon-worker axon-web
./db.sh restore <env> <file>
./compose.sh up <env>
```

A backup made against `ADMIN_DATABASE_URL` has no local service checks: stop remote writers yourself, and `restore` asks you to type `<host>/<database>` to confirm. Use the login of the role that owns the `axon` database, because the restored objects belong to the login that restores them. Without Compose, stop and start the `axon` service instead of the containers. The scripts refuse a loopback host in `ADMIN_DATABASE_URL`; for a Postgres on the same host, use its own `pg_dump --format=custom` and `pg_restore --single-transaction --exit-on-error --clean --if-exists --no-owner`.

## Upgrades

1. Make a backup (see [Backups](#backups)) and keep it until the upgrade is verified.
2. Build or pin the new images.
3. Run `./compose.sh up <env>`. Without Compose, install the new binary and web files, and restart the `axon` service.

Every role runs the embedded migrations at startup under one Postgres advisory lock, so concurrent API and worker starts are safe. Releases expand, then contract: a process of the previous release that is already running keeps working on the new schema. It cannot start again there: `MIGRATOR` keeps sqlx's `ignore_missing: false`, so a binary that lacks an applied migration stops with `VersionMissing`.

With the bundled Postgres, a rollback is therefore: stop the app services, check that the backup made before the upgrade is there, run `./db.sh drop <env> --no-stop`, restore that backup with `./db.sh restore <env> <backup>`, restore the old images, and run `./compose.sh up <env>`. In production, restore the old pin of `AXON_SERVER_IMAGE` and `AXON_WEB_IMAGE`. In qa, the mutable `axon-server:qa` and `axon-web:qa` tags are overwritten by every `build qa`, so check out the old commit and run `./compose.sh build qa`, or retag a preserved copy, before `up qa`. `db restore` leaves objects that are not in the dump, so without `db drop` the new release's tables would stay. What was written since that backup is lost.

`db drop` works only on the bundled Postgres and refuses to run while `ADMIN_DATABASE_URL` is set. To roll back with a managed Postgres:

1. Stop every axon process that uses the database.
2. Check that the backup made before the upgrade is there.
3. Connect to the `axon` database as the role that owns it, for example with `./db.sh psql <env>` and `ADMIN_DATABASE_URL`, and empty it. This deletes all data in the schema:

   ```sql
   DROP SCHEMA public CASCADE;
   CREATE SCHEMA public;
   ```

4. Restore the backup with the same login (see [Backups](#backups)).
5. Install the previous binary and web files, and start the service.

Until the first `v*` tag the schema file is edited in place instead: a checksum mismatch stops the start, and the fix is `./db.sh drop <env>` in development or `./db.sh drop <env> --no-stop` after stopping the services in qa and production, which deletes all data. On a managed Postgres, do steps 1 and 3 above instead, then start the service.

## Rotating secrets

- **Master key:**
  1. Generate a key with `openssl rand -base64 32` (on Windows, in Git Bash).
  2. Put it in front of the existing entries of `AXON__CRYPTO__KEYS` in `!ref/vault/<env>/axon.env`, as a new highest version, such as `v2:…,v1:…`.
  3. Pack the vault: `./vault.sh pack`.
  4. Restart the stack: `./compose.sh up <env>`.

  Keep every older version until the re-wrap task has re-sealed the stored values. `axon-worker` runs `secrets_rewrap` every `worker.secrets_rewrap` (default `1h`), in batches. Each tick logs `rewrapped=<n> failed=<f> remaining=<m> key_version=<v>`, where `key_version` is the version that seals now. A restart does not start a tick: the first one with the new key can come up to `worker.secrets_rewrap` later, and until then the log still shows the `remaining=0` of the old key. Remove an older version from `AXON__CRYPTO__KEYS` only once every `api` and `worker` process runs with the new key, a tick that started after that logs `remaining=0` with the new `key_version`, and no backup made before that point is kept: such a backup still holds values under the old version, and restoring it needs that version back in `AXON__CRYPTO__KEYS`. Removing a version early makes values still wrapped under it unreadable for good. A `failed` count above 0 means a key could not be re-wrapped; the log names each key by id, and its error names the master key version it needs. List that version again, or have the key's owner rotate or delete it. Until then `remaining` stays above 0 and no version may be removed.

- **Database password:**
  1. Change the password in Postgres first, because Postgres ignores a new `POSTGRES_PASSWORD` on a volume that is already initialized. Run `./db.sh psql <env>` and `\password postgres`.
  2. Update `POSTGRES_PASSWORD` in `!ref/vault/<env>/postgres.env` and `AXON__DATABASE__PASSWORD` in `!ref/vault/<env>/axon.env`.
  3. Pack the vault: `./vault.sh pack`.
  4. Restart the stack: `./compose.sh up <env>`.

- **Local key:**
  1. In `api_key` mode, delete the `AXON__AUTH__API_KEY` line from `!ref/vault/<env>/axon.env` and run `./vault.sh init <env>`. It writes a new `axk_` key and keeps every value that is already set.
  2. Pack the vault: `./vault.sh pack`.
  3. Restart the stack: `./compose.sh up <env>`. The old key stops working.

- **Vault password:**
  1. Run `./vault.sh pack --new-password` and enter the new password twice.
  2. Archives committed earlier stay readable with the old password, so if the old password leaked, rotate every secret as well (see [Vault](security.md#vault)).
