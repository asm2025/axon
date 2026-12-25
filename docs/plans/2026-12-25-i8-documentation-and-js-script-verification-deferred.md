# I8 verification deferred (human checks waiting on an outside condition)

## Follow `docs/deployment.md` on a real host

- **Item:** follow `docs/deployment.md` on a real host, once per auth mode (`oidc` and `api_key`), and try the Keycloak loopback redirect with a path (`http://127.0.0.1/auth/callback`) to see whether Keycloak accepts any port for the path form.
- **Why an agent cannot:** it needs a host and a deployed qa stack; the user builds and deploys no qa or production for now.
- **Trigger:** the user can deploy qa.
