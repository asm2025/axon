# Configuration

Every setting, the variables that set it, and the rules that refuse a bad value. The contracts are [01. Vision and architecture](contracts/01.%20Vision%20and%20architecture.md), [02. Foundation](contracts/02.%20Foundation.md) and [05. Gateway and providers](contracts/05.%20Gateway%20and%20providers.md).

## Process variables

| Variable            | Values                            | Default                                              | Notes                                                                                                                                                                                                                                                                                                                 |
| ------------------- | --------------------------------- | ---------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `AXON_ENV`          | `development`, `qa`, `production` | `development` in a debug build only                  | Any other value fails startup. A release build refuses to start without it. Applies to `axon serve` and `axon healthcheck` only; the client subcommands of the `cli` feature never read it.                                                                                                                           |
| `AXON_ROLE`         | `api`, `worker`, `all`            | `all`                                                | `api` serves HTTP, `worker` runs the periodic tasks, and `all` runs both. The qa and production compose files always name the role.                                                                                                                                                                                   |
| `AXON_CONFIG_DIR`   | A directory                       | `backend/config` of the source tree for a native run | Holds `default.toml`, `<env>.toml` and, in development only, `local.toml`. The server image sets it to `/etc/axon`; the development `app` profile mounts `backend/config` there read-only.                                                                                                                            |
| `AXON_SECRETS_FILE` | A dotenv file                     | none                                                 | Usually one environment's extracted `!ref/vault/<env>/axon.env`. `backend/.cargo/config.toml` points it at the development file for `cargo run`. When set but missing, startup fails naming the variable, the path and `vault unpack`. Its entries use the `AXON__` names below; `__FILE` variants are refused there. |
| `AXON_SERVER`       | A server URL                      | none                                                 | The server URL of the client subcommands of `cli`: overrides `server` in the CLI's `config.toml`, and `--server` overrides it. Never read by `axon serve`. The URL must be `https`, or `http` on a loopback host, with no credentials, query or fragment. |

The client subcommands keep their own `config.toml` at the OS config folder (`%APPDATA%\axon\config.toml`, `~/.config/axon/config.toml`, `~/Library/Application Support/axon/config.toml`); its keys are `server` and `output.color` (`auto`, `always` or `never`).

## Layers

The six layers, lowest first; a later layer overrides an earlier one, and a list replaces an earlier list completely:

1. `default.toml` in `AXON_CONFIG_DIR` (`backend/config/default.toml` in the source tree).
2. `<env>.toml` for the selected environment.
3. `local.toml`, in development only. Outside development the file is ignored and startup warns about it.
4. The dotenv file named by `AXON_SECRETS_FILE`.
5. `AXON__SECTION__KEY` environment variables.
6. `AXON__…__FILE` variants, which read the value from a file.

## Writing values

- `__` separates levels, and each level is lowercased: `AXON__SERVER__API_BIND` is `server.api_bind`. A name with an empty level or a `.` in a level is a malformed variable.
- The eight list settings are `auth.oidc.audiences`, `auth.oidc.scopes`, `auth.oidc.algorithms`, `server.cors.allowed_origins`, `server.trusted_proxies`, `http.extra_ca_files`, `gateway.allowed_private_hosts` and `crypto.keys`. In a variable, entries are comma-separated with surrounding whitespace trimmed; no entry may contain a comma. An empty variable sets an empty list, and an empty entry among several (`a,,b`) is refused.
- Any other empty variable counts as unset, never as an empty string.
- `AXON__…__FILE` reads the named file, strips a leading byte order mark and trims one trailing newline, then uses the contents as the value without the suffix. It is read from the process environment only; the secrets file refuses it.
- Durations are whole numbers with a unit of `ms`, `s`, `m`, `h` or `d`, and sum several groups separated by nothing or one space: `30s`, `5m`, `1h 30m`, `1d 2h 3m 4s 5ms`. A duration must be a whole number of milliseconds.
- Paths in a TOML file resolve against the directory of the file that sets them, such as `development.toml`'s `../../docker/shared/nginx/certs/…`. A path set by a variable must be absolute. A missing file is reported for `http.extra_ca_files` always and for `server.tls.cert_path` and `server.tls.key_path` only while `server.tls.enabled` is true.

## Settings

Defaults come from `backend/config/default.toml`; `none` means it sets no default. Notes state the validation rules of `backend/crates/config/src/validate.rs` and the allowed values of `backend/crates/config/src/settings.rs`.

### `server`

| Setting                       | Variable                              | Default          | Notes                                                                                                                                                                              |
| ----------------------------- | ------------------------------------- | ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `server.api_bind`             | `AXON__SERVER__API_BIND`              | `127.0.0.1:8080` | Socket address. Development sets `127.0.0.1:44410`; containers bind `0.0.0.0:8080`.                                                                                                |
| `server.worker_bind`          | `AXON__SERVER__WORKER_BIND`           | `127.0.0.1:8081` | Socket address. Development sets `127.0.0.1:44411`; containers bind `0.0.0.0:8081`.                                                                                                |
| `server.tls.enabled`          | `AXON__SERVER__TLS__ENABLED`          | `false`          | Boolean. Development enables TLS for a native run; containers turn it off behind nginx.                                                                                            |
| `server.tls.cert_path`        | `AXON__SERVER__TLS__CERT_PATH`        | none             | Required when `server.tls.enabled` is true; the file must exist. Relative only in a TOML file.                                                                                     |
| `server.tls.key_path`         | `AXON__SERVER__TLS__KEY_PATH`         | none             | Required when `server.tls.enabled` is true; the file must exist. Relative only in a TOML file.                                                                                     |
| `server.trusted_proxies`      | `AXON__SERVER__TRUSTED_PROXIES`       | `[]`             | List of CIDRs or bare addresses; a bare address is one host. List only the reverse proxy's address.                                                                                |
| `server.public_url`           | `AXON__SERVER__PUBLIC_URL`            | none             | Required outside development. An `http` or `https` URL with a host and no credentials or tokens.                                                                                   |
| `server.web_url`              | `AXON__SERVER__WEB_URL`               | none             | Required outside development. An `http` or `https` URL with a host and no credentials or tokens. The default CORS origin comes from it.                                            |
| `server.shutdown_timeout`     | `AXON__SERVER__SHUTDOWN_TIMEOUT`      | `30s`            | Duration. The qa and production overlays set `stop_grace_period: 40s` above it.                                                                                                    |
| `server.cors.allowed_origins` | `AXON__SERVER__CORS__ALLOWED_ORIGINS` | `[]`             | List of origins such as `https://app.example.com`, each the serialized form of an `http` or `https` origin. When empty, the origin of `server.web_url` is the only allowed origin. |

### `database`

| Setting                    | Variable                          | Default | Notes                                                                                                                                                                                                                                                                                                                                                                                                                          |
| -------------------------- | --------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `database.url`             | `AXON__DATABASE__URL`             | none    | Required. A `postgres://` or `postgresql://` URL with an authority. Must not carry credentials: no userinfo, no `user` query parameter, no secret query parameter that `redact_url` redacts (such as `password`, `sslpassword`, `pwd`, `secret`, `key`, `token`, `access_token`, `refresh_token`, `client_secret`, `sig` or `signature`), and no unencoded `@` in the path, query or fragment, nor `@` or `=` in the fragment. |
| `database.username`        | `AXON__DATABASE__USERNAME`        | none    | **Secret.** Required. Redacted in the startup dump.                                                                                                                                                                                                                                                                                                                                                                            |
| `database.password`        | `AXON__DATABASE__PASSWORD`        | none    | **Secret.** Required. Redacted in the startup dump.                                                                                                                                                                                                                                                                                                                                                                            |
| `database.max_connections` | `AXON__DATABASE__MAX_CONNECTIONS` | `10`    | At least `3`: the user-change listener holds one connection for good, one is spare, and requests need the rest.                                                                                                                                                                                                                                                                                                                |
| `database.acquire_timeout` | `AXON__DATABASE__ACQUIRE_TIMEOUT` | `5s`    | Duration.                                                                                                                                                                                                                                                                                                                                                                                                                      |

### `auth`

| Setting                               | Variable                                       | Default                                  | Notes                                                                                                                                                                                                                       |
| ------------------------------------- | ---------------------------------------------- | ---------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `auth.mode`                           | `AXON__AUTH__MODE`                             | `oidc`                                   | `oidc` or `api_key`.                                                                                                                                                                                                        |
| `auth.api_key`                        | `AXON__AUTH__API_KEY`                          | none                                     | **Secret.** Redacted in the startup dump. In `api_key` mode it must be `axk_` followed by exactly 43 base62 characters. In `api_key` mode OIDC settings are ignored and a warning is logged when `auth.oidc.issuer` is set. |
| `auth.principal_cache_ttl`            | `AXON__AUTH__PRINCIPAL_CACHE_TTL`              | `5m`                                     | Duration.                                                                                                                                                                                                                   |
| `auth.oidc.issuer`                    | `AXON__AUTH__OIDC__ISSUER`                     | none                                     | Required in `oidc` mode and must use `https` outside development. An `http` or `https` URL with a host and no credentials or tokens.                                                                                        |
| `auth.oidc.audiences`                 | `AXON__AUTH__OIDC__AUDIENCES`                  | `[]`                                     | List; at least one entry is required in `oidc` mode.                                                                                                                                                                        |
| `auth.oidc.web_client_id`             | `AXON__AUTH__OIDC__WEB_CLIENT_ID`              | none                                     | In `oidc` mode at least one of the three client ids is required.                                                                                                                                                            |
| `auth.oidc.app_client_id`             | `AXON__AUTH__OIDC__APP_CLIENT_ID`              | none                                     | In `oidc` mode at least one of the three client ids is required.                                                                                                                                                            |
| `auth.oidc.cli_client_id`             | `AXON__AUTH__OIDC__CLI_CLIENT_ID`              | none                                     | In `oidc` mode at least one of the three client ids is required.                                                                                                                                                            |
| `auth.oidc.scopes`                    | `AXON__AUTH__OIDC__SCOPES`                     | `openid, profile, email, offline_access` | List.                                                                                                                                                                                                                       |
| `auth.oidc.algorithms`                | `AXON__AUTH__OIDC__ALGORITHMS`                 | `RS256, ES256`                           | List; allowed values are `RS256`, `RS384`, `RS512`, `PS256`, `PS384`, `PS512`, `ES256`, `ES384` and `EdDSA`. Only asymmetric signatures are accepted; `alg: none` and HMAC are refused.                                     |
| `auth.oidc.leeway`                    | `AXON__AUTH__OIDC__LEEWAY`                     | `60s`                                    | Duration for `exp` and `nbf`.                                                                                                                                                                                               |
| `auth.oidc.jwks_refresh_interval`     | `AXON__AUTH__OIDC__JWKS_REFRESH_INTERVAL`      | `1h`                                     | Duration; at least `1m`.                                                                                                                                                                                                    |
| `auth.oidc.claims.email`              | `AXON__AUTH__OIDC__CLAIMS__EMAIL`              | `email`                                  | Claim name for the user's email.                                                                                                                                                                                            |
| `auth.oidc.claims.email_verified`     | `AXON__AUTH__OIDC__CLAIMS__EMAIL_VERIFIED`     | `email_verified`                         | Claim name for whether the email is verified.                                                                                                                                                                               |
| `auth.oidc.claims.name`               | `AXON__AUTH__OIDC__CLAIMS__NAME`               | `name`                                   | Claim name for the display name.                                                                                                                                                                                            |
| `auth.oidc.claims.preferred_username` | `AXON__AUTH__OIDC__CLAIMS__PREFERRED_USERNAME` | `preferred_username`                     | Claim name used when `name` is absent.                                                                                                                                                                                      |
| `auth.oidc.userinfo`                  | `AXON__AUTH__OIDC__USERINFO`                   | `fallback`                               | When the userinfo endpoint is asked: `fallback`, `always` or `never`.                                                                                                                                                       |
| `auth.oidc.account_url`               | `AXON__AUTH__OIDC__ACCOUNT_URL`                | none                                     | Optional `http` or `https` URL with a host and no credentials or tokens.                                                                                                                                                    |
| `auth.bootstrap.admin_email`          | `AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL`           | none                                     | Mutually exclusive with `admin_subject`. Applies only while no active admin exists; requires `email_verified = true`. Outside development `oidc` mode refuses to start with no active admin and no bootstrap rule.          |
| `auth.bootstrap.admin_subject`        | `AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT`         | none                                     | Mutually exclusive with `admin_email`. Applies only while no active admin exists.                                                                                                                                           |

### `crypto`

| Setting       | Variable             | Default | Notes                                                                                                                                                                                                                            |
| ------------- | -------------------- | ------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `crypto.keys` | `AXON__CRYPTO__KEYS` | none    | **Secret.** Redacted in the startup dump. List of `v<N>:<base64 of 32 bytes>` master keys, such as `v2:…,v1:…`; at least one entry is required in every environment, development included. The highest version seals new values. |

### `audit`

| Setting           | Variable                 | Default | Notes                                                                               |
| ----------------- | ------------------------ | ------- | ----------------------------------------------------------------------------------- |
| `audit.retention` | `AXON__AUDIT__RETENTION` | `365d`  | Duration. The `audit_retention` worker task deletes `audit_log` rows older than it. |

### `rate_limit`

| Setting                              | Variable                                     | Default | Notes                                                             |
| ------------------------------------ | -------------------------------------------- | ------- | ----------------------------------------------------------------- |
| `rate_limit.ip.per_minute`           | `AXON__RATE_LIMIT__IP__PER_MINUTE`           | `1200`  | Positive integer: per-IP rate before any credential is checked.   |
| `rate_limit.ip.burst`                | `AXON__RATE_LIMIT__IP__BURST`                | `100`   | Positive integer.                                                 |
| `rate_limit.provisioning.per_minute` | `AXON__RATE_LIMIT__PROVISIONING__PER_MINUTE` | `10`    | Positive integer: per-IP rate for requests that provision a user. |
| `rate_limit.provisioning.burst`      | `AXON__RATE_LIMIT__PROVISIONING__BURST`      | `5`     | Positive integer.                                                 |
| `rate_limit.user.per_minute`         | `AXON__RATE_LIMIT__USER__PER_MINUTE`         | `600`   | Positive integer: per-user rate for authenticated requests.       |
| `rate_limit.user.burst`              | `AXON__RATE_LIMIT__USER__BURST`              | `60`    | Positive integer.                                                 |

### `http`

| Setting                | Variable                      | Default | Notes                                                                                                                                                                                             |
| ---------------------- | ----------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `http.connect_timeout` | `AXON__HTTP__CONNECT_TIMEOUT` | `10s`   | Duration.                                                                                                                                                                                         |
| `http.request_timeout` | `AXON__HTTP__REQUEST_TIMEOUT` | `30s`   | Duration.                                                                                                                                                                                         |
| `http.user_agent`      | `AXON__HTTP__USER_AGENT`      | none    | Defaults in code to `axon/<version>`.                                                                                                                                                             |
| `http.extra_ca_files`  | `AXON__HTTP__EXTRA_CA_FILES`  | `[]`    | List of trusted CA files added to the platform store. Each file must exist; relative in a TOML file, absolute in a variable. Development names `../../docker/shared/nginx/certs/axon-dev-ca.crt`. |

### `gateway`

| Setting                          | Variable                               | Default | Notes                                                                                                                                        |
| -------------------------------- | -------------------------------------- | ------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `gateway.allowed_private_hosts` | `AXON__GATEWAY__ALLOWED_PRIVATE_HOSTS` | `[]`    | List of hosts permitted for provider calls: hostnames, IP addresses or CIDRs; a hostname or IP address may carry a `:port`, a CIDR may not. |
| `gateway.use_system_proxy`      | `AXON__GATEWAY__USE_SYSTEM_PROXY`      | `false` | Boolean: whether provider HTTP clients use the system proxy.                                                                                 |

### `worker`

| Setting                  | Variable                         | Default | Notes                                                               |
| ------------------------ | -------------------------------- | ------- | ------------------------------------------------------------------- |
| `worker.audit_retention` | `AXON__WORKER__AUDIT_RETENTION`  | `1d`    | Duration: the interval of the `audit_retention` task.               |
| `worker.secrets_rewrap`  | `AXON__WORKER__SECRETS_REWRAP`   | `1h`    | Duration, greater than `0s`: the interval of the `secrets_rewrap` task. |

### `log`

| Setting      | Variable            | Default | Notes                                                      |
| ------------ | ------------------- | ------- | ---------------------------------------------------------- |
| `log.format` | `AXON__LOG__FORMAT` | `json`  | `pretty` or `json`. `qa` and `production` refuse `pretty`. |
| `log.level`  | `AXON__LOG__LEVEL`  | `info`  | Level filter. Development sets `debug`.                    |

## Per environment

- `development.toml` sets `server.api_bind` `127.0.0.1:44410`, `server.worker_bind` `127.0.0.1:44411`, `server.public_url` `https://axongw.local:44410`, `server.web_url` `https://axongw.local:44415`, `server.tls.enabled` true with `cert_path` and `key_path` under `../../docker/shared/nginx/certs/`, `database.url` `postgres://localhost:5433/axon`, `auth.oidc.issuer` `https://axongw.local:44400`, `http.extra_ca_files` `../../docker/shared/nginx/certs/axon-dev-ca.crt`, `log.format` `pretty` and `log.level` `debug`. Audiences, client ids and the bootstrap rule come from `local.toml`, which `cargo xtask zitadel-bootstrap` writes.
- `qa.toml` and `production.toml` change only the binds to `0.0.0.0:8080` and `0.0.0.0:8081`. The deployment sets the public URLs, the database URL and credentials, the OIDC values and the bootstrap rule itself. Outside development, `server.public_url` and `server.web_url` are required, `log.format` cannot be `pretty`, and `auth.oidc.issuer` must use `https`. Both keep the default `json` logs at `info`.
- Swagger UI at `/docs` is on in `development` and `qa`, and off in `production`; `/api/openapi.json` remains in every environment.

## Web container

The web image writes `/config.json` and fills its CSP `connect-src` at container start from these variables (`docker/web/30-axon-web.sh`):

| Variable                | Values                                                                                                                                                                      | Default | Notes                                                                                                                                                                                                                                                                        |
| ----------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `AXON_WEB_ENV`          | `development`, `qa`, `production`                                                                                                                                           | none    | Required. Written to `/config.json` as `ENV`.                                                                                                                                                                                                                                |
| `AXON_WEB_API_BASE_URL` | An `http://` or `https://` URL without newlines: a host or bracketed IPv6 address, an optional port, and an optional path of `[A-Za-z0-9._~/-]*`, with no query or fragment | none    | Required. Trailing slashes are stripped. Written to `/config.json` as `API_BASE_URL`, and its origin is in `connect-src`.                                                                                                                                                    |
| `AXON_WEB_IDP_ORIGIN`   | The same URL grammar as `AXON_WEB_API_BASE_URL`                                                                                                                             | none    | Needed for web sign-in in `oidc` mode when the identity provider's origin differs from the API origin; the container starts without it, but its CSP then blocks the browser's requests to the provider. Its origin is added to `connect-src`. Leave blank in `api_key` mode. |

## Where to set them

- **Development:** non-secret settings go in `backend/config/local.toml` (git-ignored), written by `cargo xtask zitadel-bootstrap` or edited by hand; secrets go in the extracted `!ref/vault/development/axon.env`, which `AXON_SECRETS_FILE` names in a native run.
- **Compose:** non-secret deployment settings go in `docker/.env` (git-ignored; copy `docker/.env.example`), and secrets stay in the vault, reaching containers through `env_file:`. Compose reads `docker/.env` only to fill the `${VAR}` references in the compose files, never as container environment. The qa and production overlays take these `AXON__` variables from it through `x-axon-server-env`: `AXON__SERVER__PUBLIC_URL`, `AXON__SERVER__WEB_URL`, `AXON__SERVER__CORS__ALLOWED_ORIGINS`, `AXON__SERVER__TRUSTED_PROXIES`, `AXON__AUTH__MODE`, `AXON__AUTH__OIDC__ISSUER`, `AXON__AUTH__OIDC__AUDIENCES`, `AXON__AUTH__OIDC__WEB_CLIENT_ID`, `AXON__AUTH__OIDC__APP_CLIENT_ID`, `AXON__AUTH__OIDC__CLI_CLIENT_ID`, `AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL` and `AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT`. They also take `AXON_WEB_API_BASE_URL` and `AXON_WEB_IDP_ORIGIN` for `axon-web`, and `AXON_SERVER_IMAGE` and `AXON_WEB_IMAGE` for production. `AXON__DATABASE__URL` is fixed by the overlay to `postgres://axon-postgres:5432/axon`. Any other `AXON__` variable in `docker/.env`, such as `AXON__LOG__LEVEL` or `AXON__RATE_LIMIT__IP__PER_MINUTE`, is silently ignored there and needs a line in the overlay's `environment:` block.
- **Without Compose:** copy `deploy/env/<env>.env.example` to the git-ignored `deploy/env/<env>.env` and fill it in; put the secrets in the file `AXON_SECRETS_FILE` names. There is no `development.env.example`, because `development.toml`, `local.toml` and the defaults already make a native development run complete.

Invalid configuration stops startup with messages that name the key and the layer it came from. The effective configuration is logged at startup with secrets redacted.
