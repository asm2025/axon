# C2a deferred work

## Reach the development stack from a phone

- **Issue:** a phone on the local network cannot open axon while it runs in Docker. The development ports
  are published on loopback only, the phone does not resolve `axongw.local`, and it does not trust the
  development CA. The touch check in the [deferred checks](2026-12-26-c2a-web-and-zitadel-design-system-verification-deferred.md)
  waits for this.
- **Wanted:** an opt-in mode of `compose up`, off by default, that publishes the web, API and login ports to
  the local network, with steps for name resolution and the CA on both Android and iPhone. The documentation
  must warn that the initial passwords are in the README.
- **Why not now:** the user postponed it on 2026-12-26.
- **Trigger:** the user asks for it, or a plan needs a real phone, whichever comes first. (Reworded on 2026-12-28: it named 04 C5 to C7, and C7 is planned without a phone.)
