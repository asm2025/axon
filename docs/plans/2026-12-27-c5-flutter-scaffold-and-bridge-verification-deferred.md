# C5 verification deferred until a macOS machine is available

Trigger for every item below: a Mac with Xcode is available to build and run the Flutter app.

1. **macOS desktop build and sign-in.** Verify the Cargokit build, `aws-lc-sys`, secure storage through the Keychain without the data protection keychain, network client and server entitlements in a release build, the window title, and loopback OIDC sign-in/sign-out.
2. **iOS simulator build, dev CA profile trust, and sign-in.** Verify the hand-written schemes and build configurations of `development`, `qa` and `production` open in Xcode, the Cargokit build and `aws-lc-sys`, Keychain storage, and `ASWebAuthenticationSession` with `io.github.asm2025.axon.dev:/auth/callback` and `:/auth/logout`. Install `docker/shared/nginx/certs/axon-dev-ca.crt` as a simulator profile and trust it in Certificate Trust Settings.
