# C7 deferred human verification

1. **Release build TLS against a public certificate.** Install the `qa` release APK on a phone or
   emulator, point it at a server whose certificate comes from a public CA that publishes only
   revocation lists (Let's Encrypt, for example), and confirm that the sign-in screen loads instead
   of a TLS error. This proves that the `networkSecurityConfig` of the `rustls-platform-verifier` AAR
   lets Android download the revocation list. The development stack cannot prove it, because the
   verifier skips revocation checks for private CAs.
   - **Why an agent cannot:** it needs a deployed server with a public certificate.
   - **Trigger:** the first `qa` or `production` deployment behind a public certificate.
