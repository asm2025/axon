# C6: Flutter Screens Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build the data-driven Flutter screens in `app/` — Home, Profile (with account deletion), Gateway Tokens, Teams and Invites (including `<scheme>:/invite/<code>` deep links and Pending "I have an invite"), and Admin Users (including ownerless teams and user detail) — with zero Rust bridge changes and full widget, visual, responsive, and accessibility coverage.

**Architecture:** C5 already shipped the complete `app/rust/src/api/` surface and `app/lib/l10n/app_en.arb` translations. C6 extends the Dart `AxonBridge` interface (`RustAxonBridge` and `FakeAxonBridge`) to forward those existing `AxonSession` methods, adds design-system shared primitives (`AxonDialog`, `AxonConfirmDialog`, `AxonCopyButton`, `AxonPagination`, `AxonPageHeader`, `UserStatusBadge`, `AxonKeyValueList`), and replaces every C5 placeholder route in `app_router.dart`. On Android and iOS, invite deep links (`<scheme>:/invite/<code>`) use Flutter's built-in deep linking (`MainActivity` `android:sspPrefix="/invite/"` on Android, the existing `CFBundleURLTypes` on iOS) routed into `GoRouter`, with an in-memory `PendingInvite` holder so codes survive bootstrap and OIDC/`api_key` sign-in without ever touching disk or caches. On Windows, Linux and macOS invites are redeemed by pasting the link or code. One-time secrets (created token secrets, created invite links, invite codes) stay strictly in local widget state and are wiped on dialog close.

**Tech Stack:** Flutter `3.50.1` / Dart `3.14.0`, `material_ui` `^1.14.0` (never `package:flutter/material.dart`), `flutter_riverpod` `^3.5.0`, `go_router` `^18.1.0` (locked `18.2.1`), `lucide_icons_flutter` `^4.0.5`, `intl` (already in `pubspec.yaml`), `gen_l10n` (`en-US`), `axon_app_bridge` (unchanged from C5), `flutter_test` with `FakeAxonBridge` and `visual_capture_test.dart`. Zero new pub or Cargo packages.

**Spec:** [Contract 04 C6](../contracts/04.%20Client%20shells.md#c6-flutter-screens), [Flutter (`app/`)](../contracts/04.%20Client%20shells.md#flutter-app), [Web (`web/`) screens](../contracts/04.%20Client%20shells.md#screens), and [Tests](../contracts/04.%20Client%20shells.md#tests-1). Design references: [Design system README](../design/system/README.md), [KeyVault](../design/system/components/KeyVault/README.md), [UsageAudit](../design/system/components/UsageAudit/README.md), [MobileApp](../design/system/components/MobileApp/README.md), [Button](../design/system/components/Button/README.md), [Input](../design/system/components/Input/README.md), and [StatusBadge](../design/system/components/StatusBadge/README.md). Parity reference: Web C3 (`web/src/pages/`).

## Carried-over work

Every open `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-28:

- **Pulled in:** none. No open `-deferred.md` entry has a C6 trigger.
- **Open from C5 (non-blocking):** `docs/plans/2026-12-27-c5-flutter-scaffold-and-bridge-verification.md` has one open human check (an audible Windows Narrator pass); C6's human verification checklist includes a Narrator + TalkBack pass covering the real screens as well.
- **Not C6:**
  - `c5-verification-deferred` (macOS/iOS builds) waits for a Mac with Xcode; C6 adds a companion `-verification-deferred.md` for iOS deep links and macOS paste redemption.
  - `c2a-deferred` (*"Reach the development stack from a phone"*) and `c2a-verification-deferred` wait for the user or a real physical phone; C6 verifies Android on the Google APIs emulator via `10.0.2.2 axongw.local`.
  - `zitadel-v4-23-2-upgrade-deferred` waits for the next Zitadel image upgrade.
  - `f8-deferred` and `i8-deferred` wait for contract 05 or the first release.
  - `i4-verification-deferred` waits for a non-1000-UID Linux or macOS host.

## Checked before planning

Checked on 2026-12-28 at `c7369f5`, on Windows (`stage` branch):

- **Rust bridge (`app/rust/src/api/mod.rs` and `app/lib/bridge/api.dart`):** already exposes every C6 method on `AxonSession`: `deleteMe`, `tokens`, `createToken`, `revokeToken`, `teams`, `createTeam`, `team`, `renameTeam`, `deleteTeam`, `invites`, `createInvite`, `revokeInvite`, `inspectInvite`, `redeemInvite`, `setMemberRole`, `removeMember`, `users`, `user`, `updateUser`, `deleteUser`, `ownerlessTeams`, `makeTeamOwner`, `removeTeamOwner`, `deleteOwnerlessTeam`. `ApiError` already carries `kind`, `code`, `title`, `detail`, `requestId`, `status`, `retryAfterSecs`, and `teams` (for `sole_team_owner`). No Rust or FRB binding edits are needed.
- **Dart bridge surface (`app/lib/services/axon_bridge.dart`, `rust_axon_bridge.dart`, `fake_axon_bridge.dart`):** currently forwards only the C5 subset (auth + `users`). Task 1 adds the remaining 23 `AxonSession` methods.
- **Translations (`app/lib/l10n/app_en.arb`):** already includes almost every C6 string (`home*`, `profile*`, `tokens*`, `teams*`, `invite*`, `pendingHaveInvite`, `pendingJoined`, `adminUsers*`, `status*`, `common*`, `errors*`). Four keys are missing: `tokensCustomExpiryPick` (the native date+time picker button on the custom expiry option), `statusUnknown` and `roleUnknown` (the `unknown` value of `UserStatus`, `UserRole` and `TeamRole`), and `authInviteDropped` (the sign-in notice after a server change discards a pending invite).
- **Shell scrolling (`app/lib/ui/shell/app_shell.dart`):** phone (`< 600 px`) wraps the shell route's `Navigator` in `SingleChildScrollView(padding: ...)`, whereas tablet/desktop (`>= 600 px`, `_workspace`) does not scroll at all. A `Navigator` inside a scroll view takes the incoming page's height and forces it on the outgoing page during the transition, so going from a tall page to a short one throws `A RenderFlex overflowed` (confirmed with a probe test; the short placeholders hide it on phones today). Task 1 therefore removes the phone scroll view around the `Navigator` and gives every shell page its own scroll view through a shared `ShellPage` (padding inside the scroll view so focus rings are not clipped). The same probe passes with one scroll view per page.
- **Riverpod 3.5.0 defaults:** a provider that throws an `Exception` is retried up to 10 times with backoff, and `ApiError` is one (`FrbException implements Exception`); a probe counted 11 calls for one failed load. Task 1 turns this off for the whole app. Writing a `Notifier`'s state while widgets build throws `Tried to modify a provider while the widget tree was building`, and `GoRouter` runs `redirect` during the first build, so state that `redirect` writes cannot be a `Notifier` (confirmed with a probe test; a plain object behind a `Provider` works).
- **Session generation guard (`app/lib/auth/auth_controller.dart`):** `AuthController` already tracks `_sessionGeneration` internally and keeps the active page mounted during `refreshMe()` (transient errors return `ApiError` without altering `state`). Exposing `sessionGeneration` and `isCurrentSession(int)` lets screen mutations drop late errors after sign-out or server switch without calling `handleError`.
- **`GoRouter` 18.2.1 deep link parsing:** inspected `go_router-18.2.1/lib/src/{parser,configuration}.dart`. `RouteConfiguration.normalizeUri` preserves `uri.path` on custom-scheme URIs: `Uri.parse('io.github.asm2025.axon.dev:/invite/axi_123')` has `scheme = 'io.github.asm2025.axon.dev'`, `host = ''`, and `path = '/invite/axi_123'`, matching `GoRoute(path: '/invite/:code')`. When `overridePlatformDefaultLocation` is `false` (default), a non-`/` initial platform route overrides `initialLocation: '/loading'`; `redirect` then runs while `auth` is `AuthBootstrapping`, so `redirect` must capture the invite code, into the plain `PendingInvite` object, before returning `'/loading'` or `'/sign-in'`.
- **Android manifest (`app/android/app/src/main/AndroidManifest.xml`):** `MainActivity` already has `android:launchMode="singleTop"` and `android:exported="true"`, and `CallbackActivity` filters `android:scheme="${applicationId}"` with `android:sspPrefix="/auth/"`. Adding `<meta-data android:name="flutter_deeplinking_enabled" android:value="true" />` and an `<intent-filter>` on `MainActivity` with `android:scheme="${applicationId}"` and `android:sspPrefix="/invite/"` routes `:/invite/<code>` cleanly without colliding with `:/auth/`. `app/tool/check-android-release.sh` only checks `networkSecurityConfig` and R8 TLS classes, so the new intent filter does not trip it.
- **iOS and desktop:** `app/ios/Runner/Info.plist` already declares `CFBundleURLTypes` with `$(PRODUCT_BUNDLE_IDENTIFIER)`; adding `FlutterDeepLinkingEnabled: true` makes deep linking explicit. Desktop has no deep links in C6: the macOS engine (`FlutterAppDelegate.mm`) hands opened URLs only to plugins, never to the router, and the macOS bundle id is `io.github.asm2025.axon` for every `ENV`; nothing registers the scheme with Windows or Linux. Desktop users paste the link or code.
- **Existing tests (`app/test/shell_test.dart`):** directly assert `HomePlaceholder`, `ProfilePlaceholder`, `TokensPlaceholder`, `UsersPlaceholder`, count Tab stops on `/` (`keyboard_focus_shows_a_ring_on_every_shell_control`), and forbid any semantics node from having both `label` and `tooltip` (`controls_have_one_semantics_label`). Tasks 3–7 update those assertions as each placeholder is replaced, and every new `Tooltip` sets `excludeFromSemantics: true`.
- **No Audit screen in Flutter:** Contract 04 explicitly excludes Audit from Flutter. `UserDetailDialog` omits Web C3's "View audit log" link, and `InviteScreen` omits Web C3's "Open in the app" button.

## Decisions made by this plan

- **Zero new dependencies.** Flutter's built-in deep linking + `GoRouter` handles the Android and iOS custom schemes without adding `app_links`; `intl` (already in `pubspec.yaml`) formats dates and times; `material_ui`'s `showDatePicker` / `showTimePicker` handle custom token expiry.
- **Built-in deep linking on Android and iOS with an in-memory `PendingInvite`; paste on desktop.** Task 6 records the desktop path in contract 04.
  - An incoming invite URI (`/invite/:code`, `<scheme>:/invite/<code>`, or `<scheme>://invite/<code>` matching `config.urlScheme`) captured during bootstrap or sign-in lives only in a plain mutable `PendingInvite` object behind `pendingInviteProvider` (a `Provider`, never a `Notifier`, because `redirect` writes it during the first build) — never in `shared_preferences` or `flutter_secure_storage`. Nothing watches it; `redirect` reads it whenever the auth state changes.
  - Signing out (`signOut`) or hitting `AuthDisabled` clears any pending invite. So does changing to a different server URL (`changeServer`): the link does not name its server, so the app cannot tell which one the code belongs to and never carries it across a change. Because a new user may well open a link before setting the right server, the sign-in screen then says to open the invite link again (`authInviteDropped`).
  - Once `auth` reaches `AuthAuthenticated` or `AuthPending`, `app_router.dart` takes the code from `pendingInviteProvider` and navigates to `/invite/<encoded-code>`, which both `AuthAuthenticated` and `AuthPending` are permitted to display.
- **Secret hygiene mirrors Web C3.**
  - The four secret-bearing operations (`createToken`, `createInvite`, `inspectInvite`, `redeemInvite`) are plain async calls held in local `StatefulWidget` state — NEVER stored in a Riverpod `FutureProvider`/`AsyncNotifier`, `shared_preferences`, or `flutter_secure_storage`.
  - One-time reveal dialogs (created token secret and created invite link) use `AxonDialog(dismissible: false)` (`barrierDismissible: false` + `PopScope(canPop: false)`) and clear their local secret string in `dispose()` and on close.
  - One `InviteRedemptionController` (Task 5) owns the inspect/join flow for both the paste dialog and `InviteScreen`, and deduplicates `inspectInvite(code)` in memory so rebuilds or refocusing do not consume the shared provisioning rate limit (10/min, burst 5).
- **Invite link fallback when `web_url` is unset.** When `authConfig?.webUrl` is present, a newly created invite renders `<webUrl>/invite#<code>` (matching Contract 04 so recipients without the app can use the browser). When `webUrl` is null or empty, it shows the raw `code` instead of inventing an origin.
- **Responsive layout per `MobileApp/README.md`.**
  - Desktop and tablet (`>= 600 px`): hairline tables inside `surface` panels (`1 px tokens.line` border, `AxonRadius.md`) with horizontal scroll when narrower than the table's minimum width, right-aligned `metric` columns, and `eyebrow` column headers.
  - Phone (`< 600 px`): full-width hairline-divided lists on `ground` / `surface` with `1 px tokens.line` dividers and no boxed cards, ≥ 44 px touch targets on every control, and `AxonRadius.lg` (16 px) on dialogs and sheets.
- **One `AuthController` error gate everywhere.** Every screen mutation captures `final gen = authController.sessionGeneration;` before calling the bridge; on error it ignores the failure if `!mounted || !authController.isCurrentSession(gen)`, otherwise passes it through `authController.handleError(error)` and shows `ProblemAlert.fromApi` only when a non-null `ApiError` is returned. Every provider fetch goes through `sessionFetch` (Task 1), which applies the same rule.
- **No automatic provider retry.** `ProviderScope(retry: noProviderRetry)` in `main.dart` and in the tests: a failed load shows its `ProblemAlert` with Retry once, instead of calling the server up to 10 more times.
- **Providers live as long as their screen and one user's session.** Every C6 provider is `autoDispose` and watches only `sessionUserIdProvider` (the signed-in user's id, through `sessionFetch`), never `authControllerProvider` itself. `refreshMe()` replaces the auth state each time, so watching it would refetch every open provider, a just-deleted team's included; watching nothing would let one user's data outlive their session.
- **No refetching deleted resources.** After `deleteTeam`, `leave` (`removeMember` self), or `deleteUser`, the screen navigates away or closes the dialog and invalidates only list/count providers — never the deleted item's detail provider.

## Global Constraints

- Follow [docs/design/system/README.md](../design/system/README.md): warm neutrals, `1 px` `tokens.line` hairlines, no shadowed cards, no nested boxes, no gradients/blur, no zebra stripes or vertical table rules, at most one `accent` primary button per screen, no `accent` on destructive buttons, no emoji anywhere.
- Always import `package:material_ui/material_ui.dart` — never `package:flutter/material.dart`.
- US English and sentence case for every label, title, button, and message; uppercase only in `eyebrow`. Every user-facing string comes from `app/lib/l10n/app_en.arb` (no hardcoded English copy in widgets).
- Never edit generated files (`app/lib/ui/theme/tokens.g.dart`, `app/lib/bridge/**`, `app/rust/src/frb_generated.rs`, `app/lib/l10n/generated/**`).
- Every `Tooltip` MUST set `excludeFromSemantics: true` so no widget exposes both a semantics label and a tooltip (enforced by `shell_test.dart`).
- Decide phone or table layout from `MediaQuery.sizeOf(context).width`, as `isTouchLayout` does, never from a screen's own constraints: the rail makes the content narrower than 600 px on small tablets.
- Touch targets on touch/phone layouts (`isTouchLayout(context)`) MUST be ≥ 44 px; desktop buttons stay 34 px (`small: true` 28 px). Every focusable control draws `AxonFocusRing` on keyboard focus. Respect `MediaQuery.disableAnimationsOf(context)`. Layouts work down to `360 px` wide in both light and dark themes with WCAG AA text contrast.
- Disabled action buttons describe what is happening (`Saving…`, `Creating…`, `Revoking…`, `Deleting…`, `Removing…`, `Leaving…`, `Approving…`, `Disabling…`), never a spinner alone.
- After any change to the signed-in user's own account, team names, team roles, or memberships, call `ref.read(authControllerProvider.notifier).refreshMe()`.
- Run scoped commands (`flutter analyze --suppress-analytics` and `flutter test test/<file>.dart --suppress-analytics`) in Tasks 1–7, and the full suite + visual capture + Android manifest verification in Task 8. Pass `--suppress-analytics` to every `flutter` command.
- Commit directly on local `stage` using Conventional Commits (the user approved this for C6 on 2026-12-28); create no work branch; never push without user confirmation; never touch running `axon-*` containers or volumes.

## Review Focus

| Condition | Expected result | Test |
| --- | --- | --- |
| User deletes their own account in OIDC mode (`deleteMe` succeeds) | Client calls `signOut()` so tokens are cleared and OIDC end-session runs rather than leaving a stale session | Task 3, `delete_account_signs_out_cleanly_after_success` |
| `accountUrl` has a non-http(s) scheme (e.g. `javascript:` or `file:`) | No external account link renders on Profile | Task 3, `profile_ignores_unsafe_account_url_scheme` |
| User taps outside or presses Escape / Android Back on a one-time token or invite reveal dialog | Dialog stays open; only Done or the close button closes it, and closing wipes the secret from widget state and tree | Task 2, `non_dismissible_dialog_ignores_barrier_tap_and_escape`; Task 4, `closing_token_reveal_wipes_secret_and_never_persists`; Task 5, `closing_invite_reveal_wipes_link_and_never_persists` |
| Clipboard write throws `PlatformException` when tapping Copy | No unhandled exception; `AxonCopyButton` announces `"Copy failed"` via live semantics region | Task 2, `copy_button_handles_clipboard_failure_without_crashing` |
| Signed-out new user opens `<scheme>:/invite/<code>` (cold start or warm start), signs in, redeems while `pending`, and is later approved | Code survives bootstrap and sign-in in memory only (never in prefs/storage), pending user lands on `/invite/<code>` (not bounced early to `/pending`), confirms, lands on `/pending` naming the team, then enters shell on Check status | Task 6, `signed_out_new_user_deep_link_through_sign_in_and_pending_to_shell` |
| User changes server URL while a pending invite deep link is held | Pending invite code is cleared and never sent to the new server; the sign-in screen says to open the invite link again | Task 6, `changing_server_clears_pending_invite_code` |
| `InviteScreen` rebuilds (e.g. theme change or resize) while viewing `/invite/<code>` | `inspectInvite` is called once for that code, preserving the shared rate limit for Join team | Task 6, `invite_screen_inspects_once_across_rebuilds` |
| Admin deletes a user who is sole owner of a team (`sole_team_owner`) | Confirm dialog names the blocking teams (resolved from user detail, UUID fallback) and shows recovery guidance | Task 7, `sole_team_owner_delete_names_teams_and_explains_recovery_path` |
| Admin approves a pending user, disables a sole owner, demotes self, or disables self | Pending count badge updates, ownerless teams section refreshes, self-demotion calls `refreshMe()` and leaves `/admin/users`, and self-disable transitions to `/disabled` | Task 7, `approving_user_updates_pending_badge_and_disabling_refreshes_ownerless_teams`, `admin_demoting_self_refreshes_me_and_leaves_admin_users`, `admin_disabling_self_lands_on_disabled_screen` |
| Admin changes search/status filter while on page 2+, or deletes/approves the last row on page 2 | Filter change resets `page` to 1; `AxonPagination` steps back to the last valid page without rendering `"21–20 of 20"` | Task 2, `pagination_steps_back_when_page_is_past_the_end`; Task 7, `changing_filter_resets_pagination_to_page_one` |
| A screen bridge call fails after the user already signed out | Late error is ignored via `sessionGeneration`; SignInScreen does not show a spurious `ProblemAlert` or session-ended banner | Task 4, `late_token_errors_after_sign_out_show_no_alert_or_session_ended_banner` |
| A list or detail load fails | One bridge call, then `ProblemAlert` + Retry; no automatic retries | Task 4, `tokens_error_shows_problem_alert_and_retries` |
| User goes from a scrolled, tall screen to a short one | No overflow during the transition | Task 1, `shell_pages_scroll_and_change_height_without_overflow` |
| One user signs out and another signs in | No data of the first user is shown or refetched | Task 1, `session_fetch_resets_per_user_and_ignores_refresh_me` |

## File Structure

| File | Responsibility |
| --- | --- |
| `app/lib/services/axon_bridge.dart`, `rust_axon_bridge.dart`, `app/test/fakes/fake_axon_bridge.dart` | Complete `AxonBridge` surface forwarding all 23 remaining `AxonSession` methods + fake implementations |
| `app/lib/auth/{auth_controller,auth_state,pending_invite}.dart` | `sessionGeneration` / `isCurrentSession` guard; `sessionUserIdProvider`; in-memory `PendingInvite` cleared on `signOut` / `changeServer`; `AuthUnauthenticated.inviteDropped` |
| `app/lib/providers/session_fetch.dart` | `sessionFetch` (session scope and error gate of every provider) and `noProviderRetry` |
| `app/lib/ui/shell/app_shell.dart`, `app/lib/ui/shell/shell_page.dart` | One scroll view per shell page (`ShellPage`) at every width |
| `app/lib/utils/format.dart`, `app/lib/utils/invite.dart` | Date/time formatting, `isSafeHttpUrl`, `cleanNameValid`, role labels, `buildInviteLink`, `extractInviteCode`, `extractDeepLinkInviteCode` |
| `app/lib/ui/widgets/{axon_button,axon_input}.dart` | Add `AxonButtonVariant.ghostDanger`; add `mono`, `hideLabel`, `textInputAction` to `AxonTextField` |
| `app/lib/ui/widgets/{page_header,user_status_badge,axon_dialog,confirm_dialog,copy_button,pagination,section_panel,axon_notice}.dart` | Shared C6 design-system primitives |
| `app/lib/l10n/app_en.arb`, `app/lib/l10n/generated/**` | Add `tokensCustomExpiryPick`, `statusUnknown`, `roleUnknown`, `authInviteDropped` and regenerate l10n |
| `app/lib/ui/screens/home_screen.dart`, `profile_screen.dart` | Home summary + next steps; Profile (OIDC + `api_key`, `accountUrl`, `deleteMe`) |
| `app/lib/ui/screens/tokens_screen.dart`, `app/lib/providers/tokens_provider.dart` | Gateway Tokens list (`KeyVault` layout), create + non-dismissible one-time reveal, revoke |
| `app/lib/ui/screens/teams_screen.dart`, `team_detail_screen.dart`, `app/lib/providers/teams_provider.dart` | Teams list + Team Detail (members, roles, rename, invites with one-time reveal, leave, delete) |
| `app/lib/ui/widgets/{invite_redemption_controller,redeem_invite_dialog}.dart`, `app/lib/ui/screens/{invite_screen,pending_screen,sign_in_screen}.dart` | Shared inspect/redeem controller, paste-code dialog, dropped-invite notice, `/invite/:code` deep-link screen, Pending "I have an invite" |
| `app/lib/ui/screens/users_screen.dart`, `app/lib/ui/widgets/{ownerless_teams_section,user_detail_dialog}.dart`, `app/lib/providers/admin_users_provider.dart` | Admin Users search/filter/pagination, User Detail with inviter resolution, Ownerless Teams recovery |
| `app/lib/ui/screens/not_found_screen.dart`, `app/lib/router/app_router.dart`, `app/lib/main.dart` | Real routes (`/`, `/profile`, `/tokens`, `/teams`, `/teams/:teamId`, `/invite`, `/invite/:code`, `/admin/users`), `ProviderScope` retry setting, removal of `placeholders.dart` |
| `app/android/app/src/main/AndroidManifest.xml`, `app/ios/Runner/Info.plist` | Mobile deep-link registrations (`android:sspPrefix="/invite/"`, `FlutterDeepLinkingEnabled`) |
| `docs/contracts/04. Client shells.md` | Deep links on Android and iOS, paste on desktop |
| `app/test/{utils_test,c6_widgets_test,home_profile_test,tokens_screen_test,teams_screens_test,invite_deep_link_test,admin_users_screen_test,shell_test,visual_capture_test}.dart` | Unit, widget, deep-link, accessibility, and screenshot-capture tests |
| `docs/plans/2026-12-28-c6-flutter-screens-verification{,-deferred}.md` | Human verification checklist (Windows + Android emulator) and deferred iOS deep-link and macOS paste checks |

---

### Task 1: Bridge surface, session guard and provider scope, page scroll, and format/invite helpers

**Files:**
- Create: `app/lib/auth/pending_invite.dart`, `app/lib/providers/session_fetch.dart`, `app/lib/ui/shell/shell_page.dart`, `app/lib/utils/format.dart`, `app/lib/utils/invite.dart`
- Modify: `app/lib/services/axon_bridge.dart`, `app/lib/services/rust_axon_bridge.dart`, `app/lib/auth/auth_controller.dart`, `app/lib/auth/auth_state.dart`, `app/lib/ui/shell/app_shell.dart`, `app/lib/router/app_router.dart`, `app/lib/main.dart`, `app/lib/l10n/app_en.arb` (then regenerate `app/lib/l10n/generated/**`), `app/test/fakes/fake_axon_bridge.dart`, `app/test/support.dart`, `app/integration_test/smoke_test.dart`
- Test: `app/test/utils_test.dart`, `app/test/session_fetch_test.dart`, `app/test/auth_and_status_screens_test.dart`, `app/test/shell_test.dart`

**Interfaces:**
- Consumes: `rust.AxonSession` (`app/lib/bridge/api.dart`), `Bridge*` DTOs (`app/lib/bridge/api/types.dart`), `AppConfig` (`app/lib/config/app_config.dart`).
- Produces:
  - Additional methods on `AxonBridge` (and forwarded in `RustAxonBridge` / stubbed in `FakeAxonBridge`):
    ```dart
    Future<void> deleteMe(String confirmDisplayName);
    Future<List<BridgeToken>> tokens();
    Future<BridgeCreatedToken> createToken({required String name, String? expiresAt});
    Future<void> revokeToken(String id);
    Future<List<BridgeTeamMembership>> teams();
    Future<BridgeTeam> createTeam(String name);
    Future<BridgeTeamDetail> team(String id);
    Future<BridgeTeam> renameTeam(String id, String name);
    Future<void> deleteTeam(String id, String confirmName);
    Future<List<BridgeInvite>> invites(String id);
    Future<BridgeCreatedInvite> createInvite(String id, {String? email});
    Future<void> revokeInvite(String id, String inviteId);
    Future<BridgeInvitePreview> inspectInvite(String code);
    Future<BridgeTeamMembership> redeemInvite(String code);
    Future<void> setMemberRole(String id, String userId, TeamRole role);
    Future<void> removeMember(String id, String userId);
    Future<BridgeUserDetail> user(String id);
    Future<BridgeUser> updateUser(String id, {UserRole? role, UserStatus? status});
    Future<void> deleteUser(String id);
    Future<BridgeOwnerlessTeamPage> ownerlessTeams({int? page, int? pageSize});
    Future<void> makeTeamOwner(String id, String userId);
    Future<void> removeTeamOwner(String id, String userId);
    Future<void> deleteOwnerlessTeam(String id, String confirmName);
    ```
  - On `AuthController`:
    - `int get sessionGeneration`
    - `bool isCurrentSession(int generation)`
    - `signOut()`, a `changeServer()` to a different URL, and entering `AuthDisabled` clear `pendingInviteProvider`.
    - `changeServer()` ends in `AuthUnauthenticated(inviteDropped: true)` when it cleared a held code.
  - In `auth_controller.dart`: `final sessionUserIdProvider = Provider<String?>(...)`, which watches `authControllerProvider.select((s) => s is AuthAuthenticated ? s.me.user.id : null)`.
  - In `auth_state.dart`: `AuthUnauthenticated({ApiError? error, bool sessionEnded = false, bool inviteDropped = false})`.
  - In `app/lib/auth/pending_invite.dart`:
    - `final pendingInviteProvider = Provider<PendingInvite>((ref) => PendingInvite());`
    - `class PendingInvite`, a plain mutable object: `bool get isHeld`, `void set(String code)` (ignores empty trimmed strings), `String? take()` (returns the current code and forgets it), `void clear()`. Its `toString()` never shows the code.
  - In `app/lib/providers/session_fetch.dart`:
    - `Duration? noProviderRetry(int retryCount, Object error) => null;`
    - `Future<T> sessionFetch<T>(Ref ref, Future<T> Function(AxonBridge bridge) call)`: watches `sessionUserIdProvider` and returns a future that never completes while it is `null`, so a sign-out makes no call. Otherwise it captures `sessionGeneration`, awaits `call(ref.read(bridgeProvider))`, and on error never completes when `!ref.mounted` or the session is no longer current, or when `handleError(error)` returns `null`; it throws the returned `ApiError` otherwise.
  - In `app/lib/ui/shell/shell_page.dart`:
    - `ShellPage({required Widget child})`: a `SingleChildScrollView` holding `Align(alignment: Alignment.topLeft)`, `ConstrainedBox(maxWidth: AxonLayout.contentMax)` and a full-width `SizedBox`. The padding is on the scroll view: `AxonSpacing.space4` on all sides below 600 px of `MediaQuery` width, and `EdgeInsets.fromLTRB(space6, space5, space6, space6)` otherwise.
  - In `app/lib/utils/format.dart`:
    - `String formatDateTime(String? iso)` — parses ISO-8601 UTC string to local `DateFormat.yMMMd('en_US').add_jm()`, returns `'—'` for null/invalid.
    - `String formatDate(String? iso)` — parses ISO-8601 UTC string to local `DateFormat.yMMMd('en_US')`, returns `'—'` for null/invalid.
    - `bool isSafeHttpUrl(String? raw)` — `true` only for `http` or `https` with non-empty host.
    - `bool isValidName(String raw)` — the server's `clean_name` rule: `1..100` Unicode characters after trimming, counted with `.runes.length` and not `.length` (UTF-16 units), and no control characters (`< 0x20` or `0x7F..0x9F`).
    - `String userRoleLabel(AppLocalizations l10n, UserRole role)` and `String teamRoleLabel(AppLocalizations l10n, TeamRole role)` (`l10n.roleUnknown` for `unknown`).
    - `String maskedTokenPrefix(String prefix)` — returns `'$prefix••••'`.
  - In `app/lib/utils/invite.dart`:
    - `String buildInviteLink(String? webUrl, String code)` — trims trailing `/` from `webUrl` and returns `'$trimmed/invite#$code'` when non-empty; otherwise returns `code`.
    - `String extractInviteCode(String raw)` — extracts code from raw string, `https://.../invite#<code>`, or `<scheme>:/invite/<code>` / `<scheme>://invite/<code>` (URL-decoded); returns `''` when empty or invalid.
    - `String? extractDeepLinkInviteCode(Uri uri, {String? expectedScheme})` — returns decoded code when `uri` is `/invite/<code>`, `<expectedScheme>:/invite/<code>`, or `<expectedScheme>://invite/<code>`, and `null` otherwise (rejects mismatched non-empty scheme).

- [ ] **Step 1: Write failing unit tests**

In `app/test/utils_test.dart`:
- `is_safe_http_url_accepts_http_and_https_and_rejects_other_schemes`: asserts `true` for `https://axongw.local:44400/ui/console` and `http://127.0.0.1:8080`, `false` for `javascript:alert(1)`, `data:text/html,x`, `file:///etc/passwd`, `ftp://host`, `''`, `null`.
- `format_date_and_date_time_handle_valid_and_missing_values`: asserts non-empty formatted text for `'2026-12-26T12:34:56Z'`, and `'—'` for `null`, `''`, `'not-a-date'`.
- `is_valid_name_enforces_trimmed_length_and_rejects_control_chars`: asserts `true` for `'ci-runner'`, `' a '`, `'x' * 100`, `'\u{1F600}' * 100`; `false` for `''`, `'   '`, `'x' * 101`, `'bad\nname'`, `'bad\u0085name'`.
- `build_invite_link_formats_web_url_with_fragment_or_falls_back_to_code`: asserts `buildInviteLink('https://axongw.local:44415/', 'axi_abc') == 'https://axongw.local:44415/invite#axi_abc'` and `buildInviteLink(null, 'axi_abc') == 'axi_abc'`.
- `extract_invite_code_parses_raw_web_and_app_deep_links`: asserts `'axi_123'` for `'  axi_123  '`, `'https://axongw.local:44415/invite#axi_123'`, `'io.github.asm2025.axon.dev:/invite/axi_123'`, `'io.github.asm2025.axon.qa://invite/axi_123'`, `'io.github.asm2025.axon:/invite/axi%5F123'`, and `''` for `''`, `'#'`, `'https://axongw.local:44415/invite#'`.
- `extract_deep_link_invite_code_checks_expected_scheme`: asserts `'axi_123'` for `Uri.parse('io.github.asm2025.axon.dev:/invite/axi_123')` with `expectedScheme: 'io.github.asm2025.axon.dev'`, `'axi_123'` for `Uri.parse('/invite/axi_123')`, and `null` for `Uri.parse('io.github.asm2025.axon.qa:/invite/axi_123')` with `expectedScheme: 'io.github.asm2025.axon.dev'` or `Uri.parse('io.github.asm2025.axon.dev:/auth/callback?code=x')`.

In `app/test/auth_and_status_screens_test.dart`:
- `sign_out_ends_the_session_generation_and_clears_the_pending_invite`: signs in, captures `gen = controller.sessionGeneration`, holds a code in `pendingInviteProvider`, signs out, asserts `controller.isCurrentSession(gen)` is `false` and `isHeld` is `false`.
- `changing_server_reports_a_dropped_invite`: holds a code while signed out; `changeServer` to the current URL keeps it, and to another URL clears it and ends in `AuthUnauthenticated` with `inviteDropped == true`.

In `app/test/session_fetch_test.dart` (a `ProviderContainer` with `retry: noProviderRetry`):
- `session_fetch_resets_per_user_and_ignores_refresh_me`: an `autoDispose` provider built on `sessionFetch` calls the bridge once, is not called again after `refreshMe()`, makes no call while signed out, and calls again for the next user without exposing the first user's value.
- `session_fetch_drops_late_errors_and_calls_once_on_failure`: an error that arrives after sign-out leaves the provider loading and the auth state unchanged; a `serviceUnavailable` error in a live session surfaces as `AsyncError` after exactly one call.

In `app/test/shell_test.dart`:
- `shell_pages_scroll_and_change_height_without_overflow`: pumps a `GoRouter` whose `ShellRoute` uses `AppShell` with a 3000 px page and a 200 px page, each in `ShellPage`, at `360`, `768` and `1280` px; scrolls the tall page to its end, goes to the short one and back, and asserts `tester.takeException()` is `null`.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `app/`): `flutter test test/utils_test.dart test/session_fetch_test.dart test/auth_and_status_screens_test.dart test/shell_test.dart --suppress-analytics`
Expected: FAIL because the new files and methods do not exist yet.

- [ ] **Step 3: Implement bridge forwarding, `PendingInvite`, session scope, page scroll, and format/invite utils**

- Add the 23 methods to `AxonBridge`, forward them in `RustAxonBridge` (converting `int? page/pageSize` to `BigInt?` where needed), and add configurable fields/handlers and call recording in `FakeAxonBridge`.
- Add `"statusUnknown": "unknown"`, `"roleUnknown": "unknown"` and `"authInviteDropped": "The invite was not kept when the server changed. Open the invite link again."` to `app/lib/l10n/app_en.arb` and run `flutter gen-l10n --suppress-analytics`.
- Create `app/lib/auth/pending_invite.dart` (`PendingInvite` + `pendingInviteProvider`).
- Expose `sessionGeneration`, `isCurrentSession(int)` and `sessionUserIdProvider`, add `AuthUnauthenticated.inviteDropped`, and call `ref.read(pendingInviteProvider).clear()` in `signOut()`, in `changeServer()` when the canonical URL differs from the current one, and when entering `AuthDisabled`.
- Create `app/lib/providers/session_fetch.dart`, and pass `retry: noProviderRetry` to every `ProviderScope`: `app/lib/main.dart`, `pumpAxonApp` in `app/test/support.dart`, and `app/integration_test/smoke_test.dart`.
- Create `app/lib/ui/shell/shell_page.dart`. In `app/lib/ui/shell/app_shell.dart`, remove the phone `SingleChildScrollView` and `_workspace`'s `Padding`/`Align`/`ConstrainedBox`/`SizedBox` around `content`, so the shell gives the `Navigator` a bounded size at every width. In `app/lib/router/app_router.dart`, wrap the widget of every route inside the `ShellRoute` in `ShellPage`; Tasks 3–7 keep that wrapper when they replace a placeholder, and no screen adds a vertical scroll view of its own.
- Create `app/lib/utils/format.dart` and `app/lib/utils/invite.dart`.

- [ ] **Step 4: Run analyzer and scoped tests**

Run (in `app/`):
```bash
flutter analyze --suppress-analytics
flutter test test/utils_test.dart test/session_fetch_test.dart test/auth_and_status_screens_test.dart test/shell_test.dart --suppress-analytics
```
Expected: zero analyzer issues, all tests PASS.

- [ ] **Step 5: Commit**

```bash
git add app/lib/ app/test/ app/integration_test/
git commit -m "feat(app): extend Dart bridge surface, session scope, page scroll, and format/invite helpers"
```

---

### Task 2: Shared C6 design-system UI primitives and l10n addition

**Files:**
- Modify: `app/lib/l10n/app_en.arb`, `app/lib/ui/widgets/axon_button.dart`, `app/lib/ui/widgets/axon_input.dart`
- Regenerate: `app/lib/l10n/generated/**`
- Create: `app/lib/ui/widgets/{page_header,user_status_badge,axon_dialog,confirm_dialog,copy_button,pagination,section_panel,axon_notice}.dart`
- Test: `app/test/c6_widgets_test.dart`

**Interfaces:**
- Consumes: `AxonThemeTokens`, `AxonTypography`, `AxonSpacing`, `AxonRadius`, `AxonLayout`, `isTouchLayout`, `tabularNumbers` (`axon_theme.dart`, `tokens.g.dart`), `AxonButton`, `AxonIconButton`, `AxonTextField`, `AxonStatusBadge`, `ProblemAlert`, `AxonFocusRing`.
- Produces:
  - `AxonButtonVariant.ghostDanger` in `axon_button.dart` (transparent background, `tokens.danger` foreground, transparent border).
  - `AxonTextField` optional params: `bool mono = false`, `bool hideLabel = false`, `TextInputAction? textInputAction`.
  - `AxonPageHeader({String? eyebrow, required String title, String? description, List<Widget>? actions})` in `page_header.dart`.
  - `UserStatusBadge({required UserStatus status})` in `user_status_badge.dart`: maps `UserStatus.active -> AxonStatus.ok` (`●`), `pending`/`disabled`/`unknown -> AxonStatus.idle` (`○`), with `l10n.statusActive/Pending/Disabled/Unknown`.
  - `Future<T?> showAxonDialog<T>({required BuildContext context, required WidgetBuilder builder, bool dismissible = true})` and `AxonDialog({required String title, String? description, required Widget child, List<Widget>? actions, bool dismissible = true, double maxWidth = 480, VoidCallback? onClose})` in `axon_dialog.dart`: uses `tokens.surface`, `1 px tokens.line` border, `AxonRadius.lg` on phone (`< 600 px`) / `AxonRadius.md` otherwise, `tokens.shadowFloat`, `PopScope(canPop: dismissible)`, and an `AxonIconButton` close button (`tooltip: l10n.commonClose`) when `onClose` or `dismissible` allows closing.
  - `AxonConfirmDialog({required String title, required String description, required String confirmLabel, required String pendingLabel, AxonButtonVariant variant = AxonButtonVariant.danger, String? confirmValue, String? confirmInputLabel, String? confirmInputPlaceholder, required Future<ApiError?> Function() onConfirm, Widget Function(ApiError error)? errorExtraBuilder})` in `confirm_dialog.dart`: manages `pending`, typed exact confirmation (`confirmValue`, case-sensitive), `ProblemAlert.fromApi` + optional `errorExtraBuilder`, disables dismissal while `pending`, and closes itself with `true` when `onConfirm()` returns `null`.
  - `typedef ClipboardWriter = Future<void> Function(String text);` and `AxonCopyButton({required String value, String? label, bool small = false, AxonButtonVariant variant = AxonButtonVariant.secondary, ClipboardWriter? writeClipboard})` in `copy_button.dart`: catches errors from `writeClipboard` (default `(t) => Clipboard.setData(ClipboardData(text: t))`) and updates a `Semantics(liveRegion: true)` status label (`l10n.commonCopied` / `l10n.commonCopyFailed`).
  - `AxonPagination({required int page, required int pageSize, required int total, required ValueChanged<int> onPageChange})` in `pagination.dart`: hidden when `total <= pageSize && page == 1`; if `page > lastPage` (where `lastPage = max(1, (total / pageSize).ceil())`), schedules `onPageChange(lastPage)` in a post-frame callback and renders `SizedBox.shrink()` meanwhile.
  - `AxonKeyValueList({required List<({String label, Widget value})> rows})` and `AxonSurfacePanel({required Widget child})` in `section_panel.dart`: on `< 600 px`, `AxonSurfacePanel` renders full-width hairline top/bottom dividers with no boxed card; on `>= 600 px`, renders `tokens.surface` with `1 px tokens.line` border and `AxonRadius.md`.
  - `void showAxonNotice(BuildContext context, String message)` in `axon_notice.dart`: floating SnackBar styled with `tokens.surface`, `tokens.line` border, `tokens.ink` text, `tokens.shadowFloat`.

- [ ] **Step 1: Write failing widget tests in `app/test/c6_widgets_test.dart`**

- `user_status_badge_follows_design_system`: asserts `●` + `active` for `UserStatus.active`, `○` + `pending` for `UserStatus.pending`, `○` + `disabled` for `UserStatus.disabled`, `○` + `unknown` for `UserStatus.unknown`.
- `confirm_dialog_requires_exact_text_match_when_confirm_value_is_set`: opens `AxonConfirmDialog` with `confirmValue: 'core-team'`, asserts confirm button is disabled until `'core-team'` is typed verbatim (case-sensitive), fires `onConfirm`, shows `pendingLabel` while in-flight, and displays `ProblemAlert` + `errorExtraBuilder` when `onConfirm` returns an `ApiError`.
- `non_dismissible_dialog_ignores_barrier_tap_and_escape`: opens `showAxonDialog(dismissible: false, ...)`, taps outside barrier and sends `LogicalKeyboardKey.escape`, asserts dialog stays open; closes only via its explicit button. A default `dismissible: true` dialog closes on Escape.
- `copy_button_handles_clipboard_failure_without_crashing`: injects a `writeClipboard` that throws `PlatformException(code: 'denied')`, taps Copy, asserts `'Copy failed'` renders without unhandled exception.
- `pagination_disables_bounds_and_emits_adjacent_pages`: renders page 1 of 120 (`pageSize: 50`), asserts `'1–50 of 120'`, Previous disabled, tapping Next emits `2`.
- `pagination_steps_back_when_page_is_past_the_end`: renders page 2 with `total: 50, pageSize: 50`, pumps a frame, asserts `onPageChange(1)` is called and `'51–50 of 50'` never renders.
- `primitives_meet_accessibility_and_no_duplicate_tooltips`: checks contrast and tap target sizes (`>= 44 px` on phone) in both light and dark themes and verifies zero semantics nodes have both `label` and `tooltip`.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `app/`): `flutter test test/c6_widgets_test.dart --suppress-analytics`
Expected: FAIL because the new widgets do not exist yet.

- [ ] **Step 3: Implement l10n key and shared UI primitives**

- Add `"tokensCustomExpiryPick": "Choose date and time"` to `app/lib/l10n/app_en.arb` and run `flutter gen-l10n --suppress-analytics`.
- Update `axon_button.dart` (`AxonButtonVariant.ghostDanger`) and `axon_input.dart` (`mono`, `hideLabel`, `textInputAction`).
- Implement `page_header.dart`, `user_status_badge.dart`, `axon_dialog.dart`, `confirm_dialog.dart`, `copy_button.dart`, `pagination.dart`, `section_panel.dart`, and `axon_notice.dart`. Ensure every `Tooltip` sets `excludeFromSemantics: true` and every dialog respects live theme changes (reads `context.axonTokens` inside its builder).

- [ ] **Step 4: Run analyzer and scoped tests**

Run (in `app/`):
```bash
flutter analyze --suppress-analytics
flutter test test/c6_widgets_test.dart test/widgets_test.dart --suppress-analytics
```
Expected: zero analyzer issues, all tests PASS.

- [ ] **Step 5: Commit**

```bash
git add app/lib/l10n/ app/lib/ui/widgets/ app/test/c6_widgets_test.dart
git commit -m "feat(app): add shared C6 design-system dialogs, pagination, copy, and layout primitives"
```

---

### Task 3: Home and Profile screens

**Files:**
- Create: `app/lib/ui/screens/home_screen.dart`, `app/lib/ui/screens/profile_screen.dart`
- Modify: `app/lib/router/app_router.dart`, `app/lib/ui/screens/placeholders.dart`, `app/test/shell_test.dart`
- Test: `app/test/home_profile_test.dart`

**Interfaces:**
- Consumes: `authControllerProvider` (`AuthAuthenticated`, `authConfig`, `signOut()`, `sessionGeneration`, `isCurrentSession`), `bridgeProvider` (`deleteMe`, `openExternalUrl`), `AxonPageHeader`, `AxonKeyValueList`, `UserStatusBadge`, `AxonButton`, `AxonConfirmDialog`, `ProblemAlert`, `formatDate`, `isSafeHttpUrl`, `userRoleLabel`, `teamRoleLabel`.
- Produces:
  - `HomeScreen` mounted at `/`: account summary (`Name`, `Email` [shows `homeLocalKey` in `api_key` mode], `Role`, `Status` via `UserStatusBadge`, `Auth mode` in `labelMono`, `Teams` count in `metric` linking to `/teams`) and `Next steps` hairline list (`Create a gateway token` -> `/tokens`, `Create a team` -> `/teams`).
  - `ProfileScreen` mounted at `/profile`:
    - OIDC mode: `Identity` (`Name`, `Email` + `Verified`/`Not verified`, external `Manage account at identity provider` button/link via `bridge.openExternalUrl` ONLY when `isSafeHttpUrl(me.accountUrl)` is true), `Account` (`Role`, `Status`, `Member since` in `metric`, `Teams` linking to `/teams/:id` with role), `Sign out` secondary button, and `Danger zone` (`Delete my axon account` -> `AxonConfirmDialog` with `confirmValue: me.user.displayName`). On `sole_team_owner`, `errorExtraBuilder` shows `profileSoleTeamOwnerGuidance` and lists blocking team names (linking to `/teams/:id` and closing the dialog on tap; UUID fallback if not in `me.teams`). On `deleteMe` success, closes dialog and calls `controller.signOut()`.
    - `api_key` mode: shows `profileApiKeyBody` notice; hides Identity, `accountUrl`, and Danger zone (account deletion).

- [ ] **Step 1: Write failing widget tests in `app/test/home_profile_test.dart`**

- `home_shows_account_summary_and_navigates_to_tokens_and_teams`: renders authenticated OIDC user with 2 teams, asserts display name, email, role, status badge, `oidc`, count `2`, and verifies tapping `"Create a gateway token"` navigates to `/tokens` and `"Create a team"` / team count navigates to `/teams`.
- `home_in_api_key_mode_shows_local_key_and_api_key_mode`: asserts `"Local key"` and `"api_key"`.
- `profile_oidc_renders_identity_account_url_teams_and_danger_zone`: verifies display name, email, verified badge, tapping `"Manage account at identity provider"` calls `bridge.openExternalUrl(accountUrl)`, team link navigates to `/teams/<id>`.
- `profile_ignores_unsafe_account_url_scheme`: sets `accountUrl: 'javascript:alert(1)'`, asserts `"Manage account at identity provider"` does not render.
- `profile_api_key_mode_hides_idp_fields_and_account_deletion`: asserts `profileApiKeyBody` renders and `"Delete my axon account"` / `"Manage account at identity provider"` do not render.
- `delete_account_signs_out_cleanly_after_success`: opens delete dialog, confirms typing exact `displayName` enables delete button, taps delete, asserts `bridge.deleteMe(displayName)` followed by `bridge.signOut()` and landing on `SignInScreen`.
- `delete_account_sole_team_owner_names_blocking_teams_with_links`: mocks `deleteMe` throwing `ErrorCode.soleTeamOwner` with `teams: ['team-1', 'unknown-uuid']`, asserts guidance text, known team name link (tapping navigates to `/teams/team-1`), and raw UUID fallback render.
- `home_and_profile_meet_accessibility_guidelines_in_both_themes`: checks `textContrastGuideline`, `labeledTapTargetGuideline`, and `>= 44 px` phone targets at `360` and `1280` px in light and dark themes.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `app/`): `flutter test test/home_profile_test.dart --suppress-analytics`
Expected: FAIL because `HomeScreen` and `ProfileScreen` do not exist yet.

- [ ] **Step 3: Implement `HomeScreen`, `ProfileScreen`, and update router and `shell_test.dart`**

- Implement `app/lib/ui/screens/home_screen.dart` and `app/lib/ui/screens/profile_screen.dart`.
- Wire `/` -> `HomeScreen` and `/profile` -> `ProfileScreen` in `app/lib/router/app_router.dart`; remove `HomePlaceholder` and `ProfilePlaceholder` from `placeholders.dart`.
- Update `app/test/shell_test.dart` references from `HomePlaceholder`/`ProfilePlaceholder` to `HomeScreen`/`ProfileScreen` and adjust `keyboard_focus_shows_a_ring_on_every_shell_control` Tab count for Home's 3 focusable links (keeping `tab_visits_the_whole_sidebar_before_the_workspace` intact).

- [ ] **Step 4: Run analyzer and scoped tests**

Run (in `app/`):
```bash
flutter analyze --suppress-analytics
flutter test test/home_profile_test.dart test/shell_test.dart --suppress-analytics
```
Expected: zero analyzer issues, all tests PASS.

- [ ] **Step 5: Commit**

```bash
git add app/lib/ui/screens/ app/lib/router/app_router.dart app/test/
git commit -m "feat(app): add Home and Profile screens with account deletion"
```

---

### Task 4: Gateway Tokens screen

**Files:**
- Create: `app/lib/providers/tokens_provider.dart`, `app/lib/ui/screens/tokens_screen.dart`
- Modify: `app/lib/router/app_router.dart`, `app/lib/ui/screens/placeholders.dart`, `app/test/shell_test.dart`
- Test: `app/test/tokens_screen_test.dart`

**Interfaces:**
- Consumes: `sessionFetch`, `bridgeProvider` (`tokens`, `createToken`, `revokeToken`), `authControllerProvider` (`sessionGeneration`, `isCurrentSession`, `handleError`), `AxonPageHeader`, `AxonDialog`, `AxonConfirmDialog`, `AxonCopyButton`, `AxonStatusBadge`, `AxonTextField`, `AxonButton`, `ProblemAlert`, `showAxonNotice`, `formatDateTime`, `isValidName`, `maskedTokenPrefix`.
- Produces:
  - `final tokensProvider = FutureProvider.autoDispose<({List<BridgeToken> tokens, DateTime loadedAt})>(...)` in `tokens_provider.dart`: loads `bridge.tokens()` through `sessionFetch`, which resets it on sign-out or account switch and applies the error gate.
  - `TokensScreen` mounted at `/tokens`:
    - `KeyVault` layout: hairline table on `>= 600 px` (horizontal scroll if needed; columns `Name`, `Token` [`<prefix>••••` in `labelMono`], `Expires` [right-aligned `metric`, plus `▲ Expired` `AxonStatusBadge(status: AxonStatus.warn)` when `expiresAt <= loadedAt`], `Last used` [right-aligned `metric` or `Never`], `Actions` [`Revoke` `ghostDanger`]); full-width hairline list on `< 600 px`.
    - Create token dialog (local state only — NEVER cached in any Riverpod provider or persisted): name validation (`1..100`), expiry selector (`Never`, `30 days`, `90 days`, `365 days`, `Custom` using `showDatePicker` + `showTimePicker` validated to be in the future, formatted in UTC RFC 3339). On success switches to non-dismissible reveal step (`dismissible: false`), displays `AxonStatusBadge(status: AxonStatus.warn, label: l10n.tokensRevealOnce)`, `SelectableText` secret in `code` block, `AxonCopyButton`, and `Done`; invalidates `tokensProvider`. Closing clears `_createdSecret = null`.
    - Revoke action opens `AxonConfirmDialog` naming token name and masked prefix (`tokensRevokeDescription`), calls `bridge.revokeToken(id)`, invalidates `tokensProvider`, and shows `showAxonNotice(context, l10n.tokensRevoked(name))`.

- [ ] **Step 1: Write failing widget tests in `app/test/tokens_screen_test.dart`**

- `tokens_lists_masked_prefixes_expired_badge_and_never_values`: populates active token (`lastUsedAt: null`, `expiresAt: null`) and expired token (`expiresAt` in past), asserts `<prefix>••••` (no trailing chars), `Expired` badge (`▲`), and `Never`.
- `tokens_error_shows_problem_alert_and_retries`: first `tokens()` throws `serviceUnavailable`, pumps 10 seconds and asserts `ProblemAlert` + Retry button after exactly one `tokens` call; tapping Retry loads the list.
- `late_token_errors_after_sign_out_show_no_alert_or_session_ended_banner`: once with a gated `tokens()` load and once with a gated `revokeToken` from the confirm dialog, signs out through the controller while the call is open, then fails it with `ApiErrorKind.notSignedIn`; asserts `SignInScreen` shows with no `ProblemAlert` and the state is `AuthUnauthenticated` with `sessionEnded == false`.
- `tokens_create_validates_name_and_custom_expiry`: asserts empty/101-char name shows `tokensNameError` without calling `bridge.createToken`; custom expiry in the past shows `tokensCustomExpiryError`.
- `closing_token_reveal_wipes_secret_and_never_persists`: creates token with `30 days` expiry, asserts `bridge.createToken` receives an ISO future timestamp, reveal dialog shows `Shown once` + plain secret, pressing Escape or tapping barrier does NOT close dialog, tapping `Done` closes dialog and removes secret from widget tree, and `SharedPreferencesAsync` contains no trace of the secret.
- `tokens_create_surfaces_token_limit_reached_error`: mocks `createToken` throwing `ErrorCode.tokenLimitReached`, asserts translated error renders inside dialog.
- `tokens_revoke_confirms_and_invalidates_list`: taps `Revoke`, asserts confirm dialog names token and masked prefix, confirms, asserts `bridge.revokeToken(id)` was called and token disappears after reload.
- `tokens_renders_cleanly_at_360px_and_1280px_and_meets_accessibility`: tests phone list layout (`360 px`) and desktop table layout (`1280 px`) in light and dark themes with `textContrastGuideline` and `>= 44 px` phone targets.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `app/`): `flutter test test/tokens_screen_test.dart --suppress-analytics`
Expected: FAIL because `TokensScreen` and `tokens_provider.dart` do not exist yet.

- [ ] **Step 3: Implement `tokens_provider.dart`, `TokensScreen`, and update router and `shell_test.dart`**

- Implement `app/lib/providers/tokens_provider.dart` and `app/lib/ui/screens/tokens_screen.dart`.
- Wire `/tokens` -> `TokensScreen` in `app/lib/router/app_router.dart`; remove `TokensPlaceholder` from `placeholders.dart`.
- Update `app/test/shell_test.dart` references from `TokensPlaceholder` to `TokensScreen`.

- [ ] **Step 4: Run analyzer and scoped tests**

Run (in `app/`):
```bash
flutter analyze --suppress-analytics
flutter test test/tokens_screen_test.dart test/shell_test.dart --suppress-analytics
```
Expected: zero analyzer issues, all tests PASS.

- [ ] **Step 5: Commit**

```bash
git add app/lib/providers/ app/lib/ui/screens/ app/lib/router/app_router.dart app/test/
git commit -m "feat(app): add Gateway Tokens screen with one-time reveal and revoke"
```

---

### Task 5: Teams list and Team Detail screens

**Files:**
- Create: `app/lib/providers/teams_provider.dart`, `app/lib/ui/widgets/invite_redemption_controller.dart`, `app/lib/ui/widgets/redeem_invite_dialog.dart`, `app/lib/ui/screens/teams_screen.dart`, `app/lib/ui/screens/team_detail_screen.dart`
- Modify: `app/lib/router/app_router.dart`, `app/lib/ui/screens/placeholders.dart`, `app/test/shell_test.dart`
- Test: `app/test/teams_screens_test.dart`

**Interfaces:**
- Consumes: `sessionFetch`, `bridgeProvider` (`teams`, `createTeam`, `team`, `renameTeam`, `deleteTeam`, `invites`, `createInvite`, `revokeInvite`, `inspectInvite`, `redeemInvite`, `setMemberRole`, `removeMember`), `authControllerProvider` (`authConfig`, `refreshMe()`, `sessionGeneration`, `isCurrentSession`, `handleError`), Task 2 primitives, `formatDate`, `formatDateTime`, `isValidName`, `buildInviteLink`, `extractInviteCode`, `teamRoleLabel`.
- Produces:
  - In `app/lib/providers/teams_provider.dart`, each loading through `sessionFetch`:
    - `final teamsProvider = FutureProvider.autoDispose<List<BridgeTeamMembership>>(...)`
    - `final teamDetailProvider = FutureProvider.autoDispose.family<BridgeTeamDetail, String>(...)`
    - `final teamInvitesProvider = FutureProvider.autoDispose.family<List<BridgeInvite>, String>(...)`
  - In `app/lib/ui/widgets/invite_redemption_controller.dart`, the one owner of the inspect/join flow (the Dart form of Web C3's `useInviteRedemption`), used by the dialog here and by `InviteScreen` in Task 6:
    - `enum InviteRedemptionPhase { idle, inspecting, ready, joining }`
    - `class InviteRedemptionController extends ChangeNotifier`, built from the `AxonBridge` and the `AuthController`: `InviteRedemptionPhase phase`, `BridgeInvitePreview? preview`, `ApiError? problem`, `Future<void> inspect(String code)` (does nothing for a code already being inspected or ready; a failed code can be inspected again), `Future<BridgeTeamMembership?> join()`, `void reset()`. It applies the error gate, drops answers of an older `inspect` or after `dispose()`, and keeps the code out of `toString()`. The widget that uses it creates it in `initState` and disposes it; it is never in a provider.
  - In `app/lib/ui/widgets/redeem_invite_dialog.dart`:
    - `Future<BridgeTeamMembership?> showRedeemInviteDialog(BuildContext context, WidgetRef ref)`: paste link/code -> `inspect(code)` -> shows team name + expiry -> `join()` on confirmation, disables dismissal while joining, returns `BridgeTeamMembership` on success.
  - `TeamsScreen` mounted at `/teams`: hairline table (`>= 600 px`) / hairline list (`< 600 px`) of teams linking to `/teams/:teamId`, `"Join with invite"` secondary button (opens `showRedeemInviteDialog`), `"Create team"` primary button (opens create dialog -> navigates to `/teams/:id`, invalidates `teamsProvider`, calls `refreshMe()`).
  - `TeamDetailScreen` mounted at `/teams/:teamId`:
    - Back link to `/teams`, `AxonPageHeader` with `Rename` (owner), `Invite member` (owner), and `Leave team` (`danger`).
    - `Members` section: shows name, email, `UserStatusBadge`, team role, joined date (`metric`); for owners, offers `Make owner` (disabled with tooltip `excludeFromSemantics: true` + `teamsMakeOwnerNeedsActive` when `status != UserStatus.active`), `Make member` (confirmed), and `Remove` (`ghostDanger`, confirmed, hidden on self row).
    - `Open invites` section (owners only): shows email or `Anyone with the link`, expires, created, and `Revoke` (`ghostDanger`, confirmed).
    - `Invite member` dialog (owner): optional email -> `bridge.createInvite` -> non-dismissible one-time reveal step showing `buildInviteLink(authConfig?.webUrl, code)` + `AxonCopyButton` + `Shown once` + `Done`, wiping code on close and invalidating `teamInvitesProvider(teamId)`.
    - `Danger zone` (owners only): `Delete team` confirmed by typing exact team name.
    - After `deleteTeam` or `leave`: navigates to `/teams`, invalidates `teamsProvider`, calls `refreshMe()`, and NEVER invalidates `teamDetailProvider(teamId)`. After `renameTeam` or self-demotion: invalidates `teamsProvider` and `teamDetailProvider(teamId)` and calls `refreshMe()`.

- [ ] **Step 1: Write failing widget tests in `app/test/teams_screens_test.dart`**

- `teams_list_creates_team_navigates_to_detail_and_refreshes_me`: lists teams, validates empty name, creates `'Core'`, asserts `bridge.createTeam('Core')`, navigation to `/teams/<id>`, and `me` refreshed.
- `team_detail_member_hides_owner_actions_and_can_leave`: renders team where caller is `TeamRole.member`, asserts Rename, Invite member, Open invites, and Danger zone do not render; taps Leave team, confirms, asserts `bridge.removeMember(teamId, selfId)`, navigation back to `/teams`, and `bridge.team(teamId)` is NOT refetched after leaving, including after the `refreshMe()` that follows.
- `team_detail_owner_renames_and_manages_members`: renames team (refreshes `me`), asserts `Make owner` is disabled for a `pending` member, promotes an `active` member, demotes an owner after confirmation, removes another member after confirmation, and surfaces `last_team_owner` cleanly when refusing sole-owner leave/demote.
- `join_with_invite_inspects_each_code_once_and_can_retry_a_failure`: pastes a code in the `"Join with invite"` dialog, checks it twice, asserts one `inspectInvite` call; a code that fails with `ErrorCode.inviteInvalid` shows the error and can be checked again; confirming calls `redeemInvite` and opens the team.
- `closing_invite_reveal_wipes_link_and_never_persists`: creates invite with `webUrl: 'https://axongw.local:44415/'`, asserts reveal dialog shows `'https://axongw.local:44415/invite#axi_secret'`, Escape does not dismiss, tapping `Done` closes and wipes link from tree and never writes to preferences. Also verifies fallback to raw code when `webUrl` is null.
- `team_detail_revokes_invite_and_deletes_team_with_typed_name`: revokes open invite after confirmation; opens Delete team dialog, verifies exact team name match required, deletes, asserts navigation to `/teams`, `refreshMe()`, and no detail refetch.
- `teams_screens_meet_accessibility_guidelines_at_360px_and_1280px`: verifies contrast, touch targets, and zero duplicate tooltips on phone and desktop in both themes.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `app/`): `flutter test test/teams_screens_test.dart --suppress-analytics`
Expected: FAIL because the new screens and providers do not exist yet.

- [ ] **Step 3: Implement teams providers, `RedeemInviteDialog`, `TeamsScreen`, `TeamDetailScreen`, and update router and `shell_test.dart`**

- Implement `teams_provider.dart`, `invite_redemption_controller.dart`, `redeem_invite_dialog.dart`, `teams_screen.dart`, and `team_detail_screen.dart`.
- Wire `/teams` and `/teams/:teamId` in `app_router.dart`; remove `TeamsPlaceholder` from `placeholders.dart`; update `shell_test.dart`.

- [ ] **Step 4: Run analyzer and scoped tests**

Run (in `app/`):
```bash
flutter analyze --suppress-analytics
flutter test test/teams_screens_test.dart test/shell_test.dart --suppress-analytics
```
Expected: zero analyzer issues, all tests PASS.

- [ ] **Step 5: Commit**

```bash
git add app/lib/providers/ app/lib/ui/ app/lib/router/app_router.dart app/test/
git commit -m "feat(app): add Teams list, Team Detail, and invite management screens"
```

---

### Task 6: Invite deep links (`<scheme>:/invite/<code>`), Invite screen, and Pending "I have an invite"

**Files:**
- Create: `app/lib/ui/screens/invite_screen.dart`
- Modify: `app/lib/ui/screens/pending_screen.dart`, `app/lib/ui/screens/sign_in_screen.dart`, `app/lib/router/app_router.dart`, `app/android/app/src/main/AndroidManifest.xml`, `app/ios/Runner/Info.plist`, `docs/contracts/04. Client shells.md`
- Test: `app/test/invite_deep_link_test.dart`

**Interfaces:**
- Consumes: `pendingInviteProvider`, `authControllerProvider` (`AuthAuthenticated`, `AuthPending`, `refreshMe()`), `bridgeProvider` (`inspectInvite`, `redeemInvite`), `teamsProvider`, `InviteRedemptionController`, `showRedeemInviteDialog`, `StatusLayout`, `ProblemAlert`, `extractInviteCode`, `extractDeepLinkInviteCode`, `formatDateTime`.
- Produces:
  - `InviteScreen({String? code})` mounted at `/invite` and `/invite/:code` (outside `AppShell`, inside `StatusLayout`, matching Web C3):
    - Accessible to BOTH `AuthAuthenticated` AND `AuthPending`.
    - When `code` is non-empty: calls `InviteRedemptionController.inspect(code)` from `initState` (and when the code changes), so theme changes, resizes, or rebuilds do not inspect again; only Retry after a failure does. Displays team name (`heading2`), expiry (`inviteExpires`), `Join team` primary button, and `Cancel` ghost button (navigates to `/pending` if pending, `/` if active). Does NOT render `"Open in the app"`.
    - On `redeemInvite` success: for `AuthPending`, calls `refreshMe()` and navigates to `/pending` (passing joined team name via state/query or notice); for `AuthAuthenticated`, invalidates `teamsProvider`, calls `refreshMe()`, and navigates to `/teams/${joined.team.id}`.
    - When `code` is null/empty: shows paste link/code form (`inviteCodeLabel` + `Check invite`) transitioning into the same confirmation view.
  - `PendingScreen` updates:
    - Adds `"I have an invite"` secondary button opening `showRedeemInviteDialog`; on success shows `Semantics(liveRegion: true)` banner `l10n.pendingJoined(joined.team.name)` and calls `refreshMe()` so the joined team appears in the Pending teams list while the user remains on `/pending`.
  - `SignInScreen`: shows `l10n.authInviteDropped` in a `Semantics(liveRegion: true)` caption when the state is `AuthUnauthenticated` with `inviteDropped`.
  - `app_router.dart` deep-link handling (`redirect` reads and writes the plain `PendingInvite` object only; it never changes a `Notifier`):
    - Extracts invite code via `extractDeepLinkInviteCode(state.uri, expectedScheme: config.urlScheme)`.
    - If a code is present while `auth` is `AuthBootstrapping`, `AuthLoadingProfile`, `AuthUnauthenticated`, `AuthSigningIn`, `AuthSigningOut`, or `AuthBootstrapError`: stores it in `pendingInviteProvider` (in memory only) and continues redirecting to `/loading`, `/sign-in`, or `/error`.
    - When `auth` is `AuthAuthenticated` or `AuthPending`:
      - If a code is present on a non-empty scheme URI (e.g. `io.github.asm2025.axon.dev:/invite/<code>`), redirects to the normalized internal path `'/invite/${Uri.encodeComponent(code)}'`.
      - Allows `/invite` and `/invite/:code` to render directly.
      - If `pendingInviteProvider` holds a code and current path is not already `/invite/...`, takes it (`take()`) and redirects to `'/invite/${Uri.encodeComponent(code)}'`.
    - When `auth` is `AuthDisabled`: clears `pendingInviteProvider` and redirects to `/disabled`.
  - Contract 04, [Screens](../contracts/04.%20Client%20shells.md#screens-1): the flavor's deep link redeems invites on Android and iOS; on Windows, Linux and macOS the user pastes the invite link or code, because no desktop build registers the scheme, so the web's "Open in the app" opens the mobile apps only.
  - Mobile manifests:
    - `app/android/app/src/main/AndroidManifest.xml`: add `<meta-data android:name="flutter_deeplinking_enabled" android:value="true" />` and `<intent-filter>` on `MainActivity` with `ACTION_VIEW`, `DEFAULT`, `BROWSABLE`, `android:scheme="${applicationId}"`, `android:sspPrefix="/invite/"`.
    - `app/ios/Runner/Info.plist`: add `<key>FlutterDeepLinkingEnabled</key><true/>`.

- [ ] **Step 1: Write failing widget tests in `app/test/invite_deep_link_test.dart`**

- `signed_out_new_user_deep_link_through_sign_in_and_pending_to_shell`: boots signed out with initial platform route `'io.github.asm2025.axon.dev:/invite/axi_welcome'` (via `tester.binding.platformDispatcher.defaultRouteNameTestValue`), verifies user lands on `SignInScreen`, signs in as a `pending` user, verifies automatic redirect straight to `InviteScreen` showing inspected team name, taps `"Join team"`, asserts `redeemInvite('axi_welcome')` called, lands on `PendingScreen` naming the joined team, then simulates admin approval (`status: active`) and taps `"Check status"` -> enters `AppShell`. Also asserts `SharedPreferencesAsync` never stored `'axi_welcome'`.
- `warm_start_deep_link_opens_invite_screen_while_authenticated`: boots signed in on Home, delivers `'io.github.asm2025.axon.dev:/invite/axi_warm'` through `SystemChannels.navigation` (`pushRouteInformation`), verifies `InviteScreen` inspects `'axi_warm'`, confirms join, and navigates to `/teams/<id>`.
- `pending_screen_i_have_an_invite_redeems_and_stays_on_pending`: boots as `pending` user, taps `"I have an invite"`, pastes `'https://axongw.local:44415/invite#axi_paste'`, checks invite, confirms team, asserts `PendingScreen` stays visible showing `"You joined Beta team."` and lists `Beta team` after `refreshMe()`.
- `invite_screen_inspects_once_across_rebuilds`: opens `/invite/axi_once`, toggles theme from Light to Dark and resizes viewport, asserts `bridge.calls.where((c) => c == 'inspectInvite:axi_once').length == 1`.
- `invite_invalid_error_shows_problem_alert_with_retry_and_cancel`: mocks `inspectInvite` throwing `ErrorCode.inviteInvalid`, asserts translated error, Retry, and Cancel button navigating back to `/` (or `/pending` for pending user).
- `changing_server_clears_pending_invite_code`: starts signed out with deep link `'io.github.asm2025.axon.dev:/invite/axi_server_a'`, changes server to `'https://other.example'`, asserts `SignInScreen` shows `l10n.authInviteDropped`, signs in, and verifies the user lands on Home (`/`), NEVER calling `inspectInvite('axi_server_a')`.
- `invite_screen_meets_accessibility_guidelines_in_both_themes`: checks contrast, touch targets, and zero duplicate tooltips at `360` and `1280` px.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `app/`): `flutter test test/invite_deep_link_test.dart --suppress-analytics`
Expected: FAIL because `InviteScreen` and deep-link routing do not exist yet.

- [ ] **Step 3: Implement `InviteScreen`, `PendingScreen` invite action, dropped-invite notice, router deep-link flow, mobile manifests, and the contract text**

- Implement `app/lib/ui/screens/invite_screen.dart`.
- Update `app/lib/ui/screens/pending_screen.dart`, `app/lib/ui/screens/sign_in_screen.dart`, and `app/lib/router/app_router.dart`.
- Update `app/android/app/src/main/AndroidManifest.xml` and `app/ios/Runner/Info.plist`.
- Update the Screens paragraph of the Flutter section in `docs/contracts/04. Client shells.md`.

- [ ] **Step 4: Run analyzer and scoped tests**

Run (in `app/`):
```bash
flutter analyze --suppress-analytics
flutter test test/invite_deep_link_test.dart test/auth_and_status_screens_test.dart --suppress-analytics
```
Expected: zero analyzer issues, all tests PASS.

- [ ] **Step 5: Commit**

```bash
git add app/lib/ app/android/app/src/main/AndroidManifest.xml app/ios/Runner/Info.plist app/test/ "docs/contracts/04. Client shells.md"
git commit -m "feat(app): add invite deep links, Invite screen, and Pending invite redemption"
```

---

### Task 7: Admin Users screen, User Detail dialog, and Ownerless Teams section

**Files:**
- Create: `app/lib/providers/admin_users_provider.dart`, `app/lib/ui/widgets/ownerless_teams_section.dart`, `app/lib/ui/widgets/user_detail_dialog.dart`, `app/lib/ui/screens/users_screen.dart`, `app/lib/ui/screens/not_found_screen.dart`
- Modify: `app/lib/router/app_router.dart`, `app/test/shell_test.dart`
- Delete: `app/lib/ui/screens/placeholders.dart`
- Test: `app/test/admin_users_screen_test.dart`

**Interfaces:**
- Consumes: `sessionFetch`, `bridgeProvider` (`users`, `user`, `updateUser`, `deleteUser`, `ownerlessTeams`, `makeTeamOwner`, `removeTeamOwner`, `deleteOwnerlessTeam`), `pendingUsersCountProvider` (`app_shell.dart`), `authControllerProvider`, Task 2 primitives, `formatDateTime`, `userRoleLabel`, `teamRoleLabel`.
- Produces:
  - In `app/lib/providers/admin_users_provider.dart`, each provider loading through `sessionFetch`:
    - `typedef AdminUsersQuery = ({String search, UserStatus? status, int page});`
    - `final adminUsersProvider = FutureProvider.autoDispose.family<BridgeUserPage, AdminUsersQuery>(...)` (pageSize 20)
    - `final adminUserDetailProvider = FutureProvider.autoDispose.family<BridgeUserDetail, String>(...)`
    - `final adminOwnerlessTeamsProvider = FutureProvider.autoDispose.family<BridgeOwnerlessTeamPage, int>(...)` (pageSize 20)
    - Helper `void invalidateAdminUsers(WidgetRef ref, {bool includeDetails = true})` that invalidates `pendingUsersCountProvider`, `adminUsersProvider`, `adminOwnerlessTeamsProvider` (and `adminUserDetailProvider` when `includeDetails` is true — never after deleting a user!).
  - `OwnerlessTeamsSection`: hidden while loading or when `total == 0`; shows `ProblemAlert` + Retry on error; lists each ownerless team with team name + id (`labelMono`), `AxonStatusBadge(status: AxonStatus.warn, label: l10n.adminUsersNoOwner)` when no member has `TeamRole.owner`, members list with `Make owner` (for members) and `Remove as owner` (confirmed, for owners), and either `Delete team` (confirmed by typing exact team name when `canDelete == true`) or `adminUsersLocalUserOwns` caption when `canDelete == false`; paginated with `AxonPagination`.
  - `UserDetailDialog` (`showUserDetailDialog(BuildContext context, WidgetRef ref, String userId)`):
    - Displays User ID (`labelMono`), Email + Verified/Unverified, Role, `UserStatusBadge`, Created, Last seen (NO "View audit log" link!).
    - Teams list: resolves each distinct non-null `invitedBy` via `bridge.user(inviterId)` in local widget state — `404` (`ErrorCode.notFound`) renders `adminUsersUnknownInviter`, any other error renders `adminUsersInviterUnavailable`.
    - Actions: `Approve` (`pending`), `Re-enable` (`disabled`), `Disable user` (confirmed, non-disabled), `Make admin` / `Make member` (confirmed, non-pending), `Delete user` (confirmed, hidden when `user.id == selfId`; on `ErrorCode.soleTeamOwner`, `errorExtraBuilder` shows `adminUsersSoleTeamOwnerGuidance` and lists blocking team names from `detail.teams` with UUID fallback).
    - After mutating `selfId`, calls `refreshMe()`.
  - `UsersScreen` mounted at `/admin/users`: `AxonPageHeader`, `OwnerlessTeamsSection`, search field (`hideLabel: true`, debounced 200 ms, resets page to 1), status filter buttons (`All`, `Pending`, `Active`, `Disabled`, resets page to 1), hairline table (`>= 600 px`) / hairline list (`< 600 px`) with quick `Approve` button for `pending` rows and `Details` button, `AxonPagination`.
  - `NotFoundScreen` in `not_found_screen.dart` replacing `NotFoundPlaceholder`; delete `placeholders.dart`.

- [ ] **Step 1: Write failing widget tests in `app/test/admin_users_screen_test.dart`**

- `admin_users_lists_searches_filters_and_paginates`: renders users page, checks search debounces and resets page to 1, changing status filter resets page to 1 (`changing_filter_resets_pagination_to_page_one`), and Next/Previous pagination works.
- `approving_user_updates_pending_badge_and_disabling_refreshes_ownerless_teams`: quick-approves a pending user, asserts `updateUser(id, status: active)` called and sidebar pending badge updates; opens detail of a sole owner, disables them, asserts `ownerlessTeams` refreshes and displays the newly ownerless team.
- `user_detail_resolves_inviter_handles_404_tombstone_and_hides_audit_link`: opens user detail with 3 team memberships (known inviter -> displays inviter name, 404 tombstone/local inviter -> displays `'Unknown or removed user'`, 500 error inviter -> displays `'Name could not be loaded'`), and asserts `'View audit log'` does NOT render.
- `sole_team_owner_delete_names_teams_and_explains_recovery_path`: attempts to delete user whose `deleteUser` throws `ErrorCode.soleTeamOwner` with `teams: ['t1', 'raw-uuid']`, asserts `'Disable the user, settle these teams in Teams without an active owner on this page, then delete the user.'`, known team name, and `'raw-uuid'` fallback render inside the confirm dialog.
- `admin_demoting_self_refreshes_me_and_leaves_admin_users`: opens detail for `selfId`, taps `Make member`, confirms, updates fake `meValue` to `UserRole.member`, asserts `refreshMe()` runs and router redirects from `/admin/users` to `/`.
- `admin_disabling_self_lands_on_disabled_screen`: opens detail for `selfId`, disables self, updates fake `meError` to `accountDisabled`, asserts `DisabledScreen` replaces the shell.
- `ownerless_teams_handles_can_delete_true_false_no_owner_badge_and_actions`: renders two ownerless teams — one with `canDelete: true` and an owner + active member (tests Make owner, Remove as owner confirmed, Delete team confirmed with typed name), and one with `canDelete: false` and no owner (asserts `▲ No owner` badge, `adminUsersLocalUserOwns` text, and no Delete team button).
- `admin_users_meets_accessibility_guidelines_at_360px_and_1280px`: verifies contrast, touch targets, and zero duplicate tooltips in both themes.

- [ ] **Step 2: Run scoped tests to verify they fail**

Run (in `app/`): `flutter test test/admin_users_screen_test.dart --suppress-analytics`
Expected: FAIL because `UsersScreen` and its components do not exist yet.

- [ ] **Step 3: Implement Admin Users providers, widgets, `UsersScreen`, `NotFoundScreen`, and delete `placeholders.dart`**

- Implement `admin_users_provider.dart`, `ownerless_teams_section.dart`, `user_detail_dialog.dart`, `users_screen.dart`, and `not_found_screen.dart`.
- Wire `/admin/users` -> `UsersScreen` and `errorBuilder` -> `NotFoundScreen` in `app_router.dart`; delete `app/lib/ui/screens/placeholders.dart`.
- Update `app/test/shell_test.dart` references from `UsersPlaceholder` to `UsersScreen`.

- [ ] **Step 4: Run analyzer and scoped tests**

Run (in `app/`):
```bash
flutter analyze --suppress-analytics
flutter test test/admin_users_screen_test.dart test/shell_test.dart --suppress-analytics
```
Expected: zero analyzer issues, all tests PASS.

- [ ] **Step 5: Commit**

```bash
git add app/lib/ app/test/
git commit -m "feat(app): add Admin Users screen, User Detail dialog, and Ownerless Teams recovery"
```

---

### Task 8: Visual capture, full verification suite, Android manifest check, and human checklists

**Files:**
- Modify: `app/test/visual_capture_test.dart`
- Create: `docs/plans/2026-12-28-c6-flutter-screens-verification.md`, `docs/plans/2026-12-28-c6-flutter-screens-verification-deferred.md`

**Interfaces:**
- Consumes: every C6 screen and `FakeAxonBridge` populated with realistic synthetic data (long names, expired tokens, open invites, ownerless teams with `canDelete: true` and `false`, pending/active/disabled users).
- Produces:
  - Extended `app/test/visual_capture_test.dart` capturing `home`, `profile`, `tokens`, `teams`, `team-detail`, `invite`, and `admin-users` at `360`, `768`, and `1280` px in both `light` and `dark` themes when `AXON_CAPTURE_DIR` is set.
  - Human verification checklists for Windows + Android emulator (the C3 approval-and-team flow + Android deep links + screen readers) and deferred iOS deep-link and macOS paste verification.

- [ ] **Step 1: Extend `app/test/visual_capture_test.dart` for every C6 screen**

Add synthetic scenarios (never real secrets) for `home`, `profile`, `tokens`, `teams`, `team-detail`, `invite`, and `admin-users` (including an ownerless team with `canDelete: false` and `No owner`, plus pending/active/disabled users) across `360×800`, `768×1024`, and `1280×800` in both light and dark themes.

- [ ] **Step 2: Capture and visually inspect every C6 screen**

Run (in `app/`, Git Bash):
```bash
AXON_CAPTURE_DIR='D:/Work/rust/axon/!tmp/c6-captures' flutter test test/visual_capture_test.dart --suppress-analytics
```
Inspect representative captures across all 7 screens at `360`, `768`, and `1280` px in light and dark themes by opening the generated PNGs. Verify:
- Zero overflow, clipped text, or cut-off focus rings at `360 px`
- Full-width hairline lists on phone (no boxed cards), hairline tables with right-aligned `metric` columns on tablet/desktop
- Readable contrast in both themes, at most one `accent` primary button per screen, no emoji

Fix any visual defect before proceeding.

- [ ] **Step 3: Run full Flutter, bridge, and Android manifest verification**

Run:
```bash
# In app/
flutter analyze --suppress-analytics
flutter test --suppress-analytics
flutter build apk --debug --flavor development --dart-define-from-file=config/development.json --suppress-analytics

# In backend/
cargo xtask bridge --check
cargo xtask tokens --check
```
Verify:
- `flutter analyze` reports zero issues; every widget and unit test passes.
- `cargo xtask bridge --check` and `cargo xtask tokens --check` pass (zero Rust/generated drift).
- Inspect the merged Android development manifest (`app/build/app/intermediates/merged_manifests/developmentDebug/processDevelopmentDebugManifest/AndroidManifest.xml`) and confirm `MainActivity` carries `flutter_deeplinking_enabled=true` and `android:scheme="io.github.asm2025.axon.dev"` with `android:sspPrefix="/invite/"`, while `CallbackActivity` retains `android:sspPrefix="/auth/"`.
- Verify `app/android/app/src/qa/AndroidManifest.xml` and `production/AndroidManifest.xml` are unchanged. Both must keep `tools:remove="android:networkSecurityConfig"`, which strips the config that the TLS verifier's AAR declares; never delete that line.

- [ ] **Step 4: Write the C6 human verification checklists**

- Create `docs/plans/2026-12-28-c6-flutter-screens-verification.md` covering:
  1. **Windows full C3 approval-and-team flow:** `member@axongw.dev` signs in and lands on Pending; `admin@axongw.dev` sees the pending count badge in Users, inspects the pending user detail, and approves them; member clicks Check status and enters Home; member creates a gateway token (verifies one-time reveal + masked list + revoke), creates a team, and invites the admin (verifies `<web_url>/invite#<code>` reveal); admin redeems by pasting the link in Teams "Join with invite" and appears in Team Detail; ownerless-teams recovery check and Profile account deletion check on a throwaway user.
  2. **Android emulator full flow and deep links:** on Google APIs emulator (`app/tool/android-dev`), verify the same screens at phone width (full-width hairline lists, ≥ 44 px touch targets, live theme switching inside open dialogs/sheets), plus opening `io.github.asm2025.axon.dev:/invite/<code>` via `adb shell am start -a android.intent.action.VIEW -d "io.github.asm2025.axon.dev:/invite/<code>"` (and via "Open in the app" on the web invite page in Chrome) in both cold-start signed-out and warm-start signed-in states.
  3. **Screen reader pass:** Narrator on Windows (also closing C5's open Narrator note) and TalkBack on the Android emulator across Home, Profile, Tokens, Teams, Invite, and Users.
  4. **Opt-in integration smoke test** on Windows and Android emulator.
- Create `docs/plans/2026-12-28-c6-flutter-screens-verification-deferred.md` covering iOS custom-scheme invite deep links (`io.github.asm2025.axon.dev:/invite/<code>`, cold and warm start) and macOS invite redemption by paste, once a Mac with Xcode is available.

- [ ] **Step 5: Commit**

```bash
git add app/test/visual_capture_test.dart docs/plans/2026-12-28-c6-flutter-screens-verification.md docs/plans/2026-12-28-c6-flutter-screens-verification-deferred.md
git commit -m "test(app): add C6 visual capture scenarios and human verification checklists"
```
