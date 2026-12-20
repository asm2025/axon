# Deployment

This guide holds the deployment rules recorded by F8. Contract 03, I8 completes the file with qa and production deployment, identity provider requirements, database privileges, backups, upgrades and key rotation.

## Reverse proxy

Run axon behind a reverse proxy that terminates TLS for the public API and adds HSTS. The proxy must pass request bodies on `DELETE`: `DELETE /api/v1/me` carries `confirm_display_name` and `DELETE /api/v1/teams/{id}` carries `confirm_name`. Caddy and nginx pass `DELETE` bodies by default; a proxy that drops or refuses them breaks account and team deletion.

A minimal Caddy site for the published API port:

```caddyfile
api.example.com {
    reverse_proxy 127.0.0.1:8080
    header Strict-Transport-Security "max-age=31536000; includeSubDomains"
}
```

Replace the host name and upstream address with the deployment's `server.public_url` origin and the address of the axon API listener. The proxy is also the right place for connection limits and any per-client limits that should apply across restarts.

## Trusted proxy address

`server.trusted_proxies` lists only the reverse proxy's address as axon sees it on the connection. Do not list client networks, private ranges or wildcards: a peer in that list can claim any client address in `X-Forwarded-For`, and the per-IP and provisioning rate limits and the forwarded client address in logs follow that claim. A peer not listed is treated as the client and its `X-Forwarded-For` header is ignored.

With Docker's published ports, a request through the proxy reaches the API container from Docker's bridge gateway rather than the proxy's own address, so the listed address is the `axon-net` gateway (for example `172.31.0.1/32`). That is safe only while the published ports listen on loopback (`127.0.0.1:8080`); contract 03 requires that loopback binding so no host can reach the container port directly and spoof the gateway address. The reverse proxy itself connects to that loopback port.

## Identity provider redirects

When Swagger UI sign-in is wanted, register this redirect URL for the web client at the identity provider:

`<server.public_url>/docs/oauth2-redirect.html`

`server.public_url` is the API's public URL, without a trailing slash in the example. Swagger UI is served in `development` and `qa`; `/docs` is off in `production`, so production does not need this redirect. Contract 03 lists the redirects for the web app, the app and the CLI alongside this one.
