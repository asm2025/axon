# C6 verification deferred until a macOS machine is available

Trigger for every item below: a Mac with Xcode is available to build and run the Flutter app.

1. **iOS custom-scheme invite deep links.** Build and run the `development` flavor on an iOS
   simulator or device. Confirm `FlutterDeepLinkingEnabled` with the existing
   `CFBundleURLTypes` scheme (`$(PRODUCT_BUNDLE_IDENTIFIER)`, `io.github.asm2025.axon.dev`)
   delivers `io.github.asm2025.axon.dev:/invite/<code>` to the router. Check a cold start while
   signed out (sign in, land on the Invite screen naming the team, join, land on Pending naming
   the team, enter the shell after approval) and a warm start while signed in (Invite screen,
   then Team Detail after Join). Confirm the pending code survives bootstrap and sign-in in
   memory only and never appears in preferences or secure storage, and that a server URL change
   clears it with the dropped-invite notice on sign-in.
   - **Why an agent cannot:** no Mac with Xcode is available on this host, so the iOS build and
     simulator or device deep-link delivery cannot run.
   - **Trigger:** a Mac with Xcode is available.

2. **macOS invite redemption by paste.** On a macOS desktop build, confirm opening an invite
   link is not registered by the OS, so the Teams "Join with invite" dialog and the Pending
   screen's "I have an invite" dialog redeem a pasted `<web_url>/invite#<code>` link or raw code,
   name the team, and open the team (or keep the user on Pending); confirm the web's "Open in the
   app" button targets only the mobile schemes and does not affect desktop users.
   - **Why an agent cannot:** no Mac is available on this host to build and run the macOS desktop
     target.
   - **Trigger:** a Mac with Xcode is available.
