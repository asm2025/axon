import 'dart:async';

import 'package:axon/auth/auth_controller.dart';
import 'package:axon/auth/auth_state.dart';
import 'package:axon/auth/pending_invite.dart';
import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/main.dart';
import 'package:axon/ui/screens/sign_in_screen.dart';
import 'package:axon/ui/shell/app_shell.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:axon/ui/widgets/axon_input.dart';
import 'package:axon/ui/widgets/problem_alert.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fakes/fake_axon_bridge.dart';
import 'support.dart';

const _apiKeyConfig = BridgeAuthConfig(mode: AuthMode.apiKey);
const _disabled = ApiError(
  kind: ApiErrorKind.problem,
  code: ErrorCode.accountDisabled,
  title: 'Account disabled',
  status: 403,
);
const _pending = ApiError(
  kind: ApiErrorKind.problem,
  code: ErrorCode.accountPending,
  title: 'Pending',
  status: 403,
);
const _unauthenticatedProblem = ApiError(
  kind: ApiErrorKind.problem,
  code: ErrorCode.unauthenticated,
  title: 'Authentication required',
  status: 401,
);
const _storage = ApiError(
  kind: ApiErrorKind.storage,
  title: 'the secure storage failed',
);

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(useMemoryPreferences);

  testWidgets(
    'boot_with_no_session_redirects_to_sign_in_showing_server_url_and_oidc_button',
    (tester) async {
      final bridge = FakeAxonBridge();
      await pumpAxonApp(tester, bridge);
      expect(find.text('https://axongw.local:44410'), findsOneWidget);
      expect(find.text('Sign in'), findsOneWidget);
      expect(find.byType(SignInScreen), findsOneWidget);
    },
  );

  testWidgets(
    'oidc_desktop_sign_in_opens_browser_waits_loopback_and_enters_shell',
    (tester) async {
      final bridge = FakeAxonBridge()..meValue = fakeMe();
      await pumpAxonApp(tester, bridge);
      await tester.tap(find.text('Sign in'));
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('startDesktopPkce'));
      expect(bridge.calls, contains('waitDesktopPkce:desktop-pending'));
      expect(
        bridge.calls.where((c) => c.startsWith('openExternalUrl:')).length,
        1,
      );
      expect(find.byType(AppShell), findsOneWidget);
    },
  );

  testWidgets('oidc_mobile_sign_in_uses_flavor_scheme_and_exchanges_code', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()..meValue = fakeMe();
    await pumpAxonApp(tester, bridge, platform: TargetPlatform.android);
    await tester.tap(find.text('Sign in'));
    await tester.pumpAndSettle();
    expect(
      bridge.calls,
      contains('startMobilePkce:io.github.asm2025.axon.dev:/auth/callback'),
    );
    expect(
      bridge.calls.any(
        (c) => c.startsWith('completeMobilePkce:mobile-pending:'),
      ),
      isTrue,
    );
    expect(find.byType(AppShell), findsOneWidget);
  });

  testWidgets('canceled_oidc_sign_in_returns_to_sign_in_cleanly', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()..blockDesktopWait = true;
    await pumpAxonApp(tester, bridge);
    await tester.tap(find.text('Sign in'));
    await tester.pump();
    expect(find.text('Signing in…'), findsOneWidget);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(find.text('Sign in'), findsOneWidget);
    expect(find.byType(SignInScreen), findsOneWidget);

    bridge.blockDesktopWait = false;
    bridge.waitDesktopTimeout = 'loopback timed out';
    await tester.tap(find.text('Sign in'));
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen), findsOneWidget);
  });

  testWidgets('api_key_mode_shows_local_key_field_and_signs_in', (
    tester,
  ) async {
    final bridge = FakeAxonBridge(authConfigValue: _apiKeyConfig)
      ..meValue = fakeMe();
    await pumpAxonApp(tester, bridge);
    expect(find.text('Local key'), findsOneWidget);
    await tester.enterText(find.byType(TextField), 'local-secret');
    await tester.tap(find.text('Sign in'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('signInWithApiKey'));
    expect(find.byType(AppShell), findsOneWidget);
  });

  testWidgets('api_key_wrong_key_shows_wrong_key_message', (tester) async {
    final bridge = FakeAxonBridge(authConfigValue: _apiKeyConfig)
      ..signInApiKeyError = _unauthenticatedProblem;
    await pumpAxonApp(tester, bridge);
    await tester.enterText(find.byType(TextField), 'wrong');
    await tester.tap(find.text('Sign in'));
    await tester.pumpAndSettle();
    expect(
      find.text('That key is not valid. Check the key and try again.'),
      findsOneWidget,
    );
    expect(find.byType(SignInScreen), findsOneWidget);
  });

  testWidgets(
    'change_server_rejects_insecure_or_unreachable_url_without_clearing_session',
    (tester) async {
      final bridge = FakeAxonBridge();
      await pumpAxonApp(tester, bridge);
      await tester.tap(find.text('Change'));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(AxonTextField), 'http://example.com');
      await tester.tap(find.text('Save'));
      await tester.pumpAndSettle();
      expect(
        find.text(
          'Enter a valid https URL (http is allowed only for a loopback host).',
        ),
        findsOneWidget,
      );
      expect(bridge.calls, isNot(contains('signOut:')));
      expect(find.text('https://axongw.local:44410'), findsOneWidget);

      await tester.enterText(
        find.byType(AxonTextField),
        'https://unreachable.example',
      );
      await tester.tap(find.text('Save'));
      await tester.pumpAndSettle();
      expect(
        find.text('axon could not be reached at that address.'),
        findsOneWidget,
      );
      expect(bridge.calls, isNot(contains('signOut:')));
      expect(find.text('https://axongw.local:44410'), findsOneWidget);
    },
  );

  testWidgets('change_server_clears_session_and_saves_only_after_discovery', (
    tester,
  ) async {
    final bridge = FakeAxonBridge();
    await pumpAxonApp(tester, bridge);
    await tester.tap(find.text('Change'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(AxonTextField), 'https://new.example');
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    final order = bridge.calls
        .where(
          (c) => !c.startsWith('me') && c != 'isSignedIn' && c != 'authConfig',
        )
        .toList();
    expect(
      order,
      containsAllInOrder([
        'validate:https://new.example',
        'discover:https://new.example',
        'signOutLocal',
        'openSession:development:https://new.example',
      ]),
    );
    expect(
      await SharedPreferencesAsync().getString('axon.development.server_url'),
      'https://new.example',
    );
    expect(find.text('https://new.example'), findsOneWidget);
    expect(
      bridge.calls.where(
        (c) => c.startsWith('signOut:') || c.contains('Logout'),
      ),
      isEmpty,
    );
  });

  testWidgets(
    'pending_user_routes_to_pending_screen_lists_teams_and_refreshes_into_shell',
    (tester) async {
      final bridge = FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          role: UserRole.member,
          status: UserStatus.pending,
          teams: [fakeTeam('t1', 'Alpha team')],
        );
      await pumpAxonApp(tester, bridge);
      expect(find.text('Waiting for approval'), findsOneWidget);
      expect(find.text('Alpha team'), findsOneWidget);
      bridge.meValue = fakeMe(role: UserRole.member, status: UserStatus.active);
      await tester.tap(find.text('Check status'));
      await tester.pumpAndSettle();
      expect(find.byType(AppShell), findsOneWidget);
    },
  );

  testWidgets('disabled_account_403_routes_to_disabled_screen', (tester) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meError = _disabled;
    await pumpAxonApp(tester, bridge);
    expect(find.text('Account disabled'), findsOneWidget);
    expect(find.text('Sign out'), findsOneWidget);
  });

  testWidgets('transient_503_shows_retryable_error_without_signing_out', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meError = const ApiError(
        kind: ApiErrorKind.problem,
        code: ErrorCode.serviceUnavailable,
        title: 'Service unavailable',
        status: 503,
      );
    await pumpAxonApp(tester, bridge);
    expect(find.text('Retry'), findsOneWidget);
    expect(find.text('Change server URL'), findsOneWidget);
    expect(bridge.calls.where((c) => c.startsWith('signOut')), isEmpty);
    bridge.meError = null;
    bridge.meValue = fakeMe();
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(find.byType(AppShell), findsOneWidget);
  });

  testWidgets('boot_with_refused_refresh_routes_to_sign_in', (tester) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meError = const ApiError(
        kind: ApiErrorKind.notSignedIn,
        title: 'not signed in',
      );
    await pumpAxonApp(tester, bridge);
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(
      find.text('Your session is not valid. Sign in again.'),
      findsOneWidget,
    );
  });

  testWidgets('session_that_ends_in_the_shell_routes_to_sign_in', (
    tester,
  ) async {
    for (final error in [
      const ApiError(kind: ApiErrorKind.notSignedIn, title: 'not signed in'),
      _unauthenticatedProblem,
    ]) {
      final bridge = FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe()
        ..usersError = error;
      await pumpAxonApp(tester, bridge);
      expect(find.byType(SignInScreen), findsOneWidget);
      expect(
        find.text('Your session is not valid. Sign in again.'),
        findsOneWidget,
      );
      await tester.pumpWidget(const SizedBox());
      await tester.pumpAndSettle();
    }
  });

  testWidgets('account_disabled_during_use_routes_to_disabled_screen', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe()
      ..usersError = _disabled;
    await pumpAxonApp(tester, bridge);
    expect(find.text('Account disabled'), findsOneWidget);
  });

  testWidgets('account_pending_during_use_routes_to_pending_screen', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe()
      ..usersError = _pending;
    await pumpAxonApp(tester, bridge);
    expect(find.text('Waiting for approval'), findsOneWidget);
  });

  testWidgets('sign_out_clears_local_session_even_if_browser_logout_canceled', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe()
      ..failLogoutWait = true
      ..signOutResult = const BridgeSignOutResult(
        wasSignedIn: true,
        revocation: BridgeRevocation.revoked,
        endSessionUrl: 'https://idp.example/logout?state=x',
        logoutPendingId: 'logout-pending',
      );
    await pumpAxonApp(tester, bridge);
    await tester.tap(find.byKey(const ValueKey('user-card')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('signOut:'));
    expect(bridge.calls, contains('cancelDesktopLogout:logout-pending'));
    expect(find.byType(SignInScreen), findsOneWidget);
  });

  testWidgets(
    'storage_error_shows_retryable_error_and_does_not_look_signed_out',
    (tester) async {
      final bridge = FakeAxonBridge()
        ..signedIn = true
        ..meError = _storage;
      await pumpAxonApp(tester, bridge);
      expect(find.text('Retry'), findsOneWidget);
      expect(find.text('Change server URL'), findsOneWidget);
      expect(find.byType(SignInScreen), findsNothing);
      expect(bridge.calls.where((c) => c.startsWith('signOut')), isEmpty);
    },
  );

  testWidgets('status_screens_meet_accessibility_guidelines_in_both_themes', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    Future<void> check(FakeAxonBridge bridge, Size size) async {
      await pumpAxonApp(tester, bridge, size: size);
      final container = ProviderScope.containerOf(
        tester.element(find.byType(AxonApp)),
      );
      for (final mode in [ThemeMode.light, ThemeMode.dark]) {
        await container.read(themeControllerProvider.notifier).setMode(mode);
        await tester.pumpAndSettle();
        await expectLater(tester, meetsGuideline(textContrastGuideline));
        await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
      }
      await tester.pumpWidget(const SizedBox());
      await tester.pumpAndSettle();
    }

    await check(FakeAxonBridge(), const Size(360, 800));
    await check(FakeAxonBridge(), const Size(1280, 800));
    await check(
      FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          role: UserRole.member,
          status: UserStatus.pending,
          teams: [fakeTeam('t1', 'Alpha')],
        ),
      const Size(360, 800),
    );
    await check(
      FakeAxonBridge()
        ..signedIn = true
        ..meError = _disabled,
      const Size(1280, 800),
    );
    await check(
      FakeAxonBridge()
        ..signedIn = true
        ..meError = _storage,
      const Size(360, 800),
    );
    handle.dispose();
  });

  testWidgets('mobile_oidc_cancel_returns_cleanly_and_drops_pending_state', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..waitMobileError = PlatformException(
        code: 'CANCELED',
        message: 'User canceled login',
      );
    await pumpAxonApp(tester, bridge, platform: TargetPlatform.android);
    await tester.tap(find.text('Sign in'));
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(find.byType(ProblemAlert), findsNothing);
    expect(find.textContaining('CANCELED'), findsNothing);
    expect(bridge.calls, contains('cancelMobilePkce:mobile-pending'));
  });

  testWidgets(
    'desktop_browser_launch_failure_cancels_pending_and_shows_localized_error',
    (tester) async {
      final bridge = FakeAxonBridge()
        ..openExternalUrlError = PlatformException(code: 'open_url_failed');
      await pumpAxonApp(tester, bridge);
      await tester.tap(find.text('Sign in'));
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('cancelDesktopPkce:desktop-pending'));
      expect(find.byType(SignInScreen), findsOneWidget);
      expect(find.byType(ProblemAlert), findsOneWidget);
      expect(
        find.text('Sign-in could not be started. Try again.'),
        findsOneWidget,
      );
      expect(find.textContaining('open_url_failed'), findsNothing);
    },
  );

  testWidgets(
    'cancel_during_desktop_pkce_start_cancels_returned_pending_without_browser',
    (tester) async {
      final bridge = FakeAxonBridge()..blockStartDesktop = true;
      await pumpAxonApp(tester, bridge);
      await tester.tap(find.text('Sign in'));
      await tester.pump();
      expect(find.text('Signing in…'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pump();
      bridge.startDesktopCompleter!.complete();
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('cancelDesktopPkce:desktop-pending'));
      expect(
        bridge.calls.where((c) => c.startsWith('openExternalUrl:')),
        isEmpty,
      );
      expect(find.byType(SignInScreen), findsOneWidget);
      expect(find.byType(ProblemAlert), findsNothing);
    },
  );

  testWidgets('sign_out_storage_failure_shows_error_and_keeps_session', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe()
      ..signOutError = _storage;
    await pumpAxonApp(tester, bridge);
    await tester.tap(find.byKey(const ValueKey('user-card')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    expect(find.text('axon could not sign out'), findsOneWidget);
    expect(find.textContaining('secure storage'), findsOneWidget);
    expect(find.byType(SignInScreen), findsNothing);
    expect(bridge.signedIn, isTrue);
    bridge.signOutError = null;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(bridge.calls.where((c) => c.startsWith('signOut:')).length, 2);
  });

  testWidgets('pending_refresh_failure_shows_localized_error', (tester) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(
        role: UserRole.member,
        status: UserStatus.pending,
        teams: [fakeTeam('t1', 'Alpha')],
      );
    await pumpAxonApp(tester, bridge);
    expect(find.text('Waiting for approval'), findsOneWidget);
    bridge.meError = const ApiError(
      kind: ApiErrorKind.problem,
      code: ErrorCode.serviceUnavailable,
      title: 'Service unavailable',
      status: 503,
    );
    await tester.tap(find.text('Check status'));
    await tester.pumpAndSettle();
    expect(
      find.text(
        'The service is temporarily unavailable. Try again in a moment.',
      ),
      findsOneWidget,
    );
    expect(find.text('Waiting for approval'), findsOneWidget);
  });

  testWidgets('boot_account_pending_without_profile_shows_pending_screen', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meError = _pending;
    await pumpAxonApp(tester, bridge);
    expect(find.text('Waiting for approval'), findsOneWidget);
    expect(find.text('axon could not start'), findsNothing);
  });

  testWidgets('cancel_after_the_browser_callback_completes_the_sign_in', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..meValue = fakeMe()
      ..blockDesktopWait = true
      ..desktopCallbackArrived = true;
    await pumpAxonApp(tester, bridge);
    await tester.tap(find.text('Sign in'));
    await tester.pump();
    await tester.tap(find.text('Cancel'));
    await tester.pump();
    bridge.desktopWaitCompleter!.complete();
    await tester.pumpAndSettle();
    expect(bridge.signedIn, isTrue);
    expect(find.byType(AppShell), findsOneWidget);
  });

  testWidgets('mobile_sign_in_offers_no_cancel_after_the_callback', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..meValue = fakeMe()
      ..completeMobileGate = Completer<void>();
    await pumpAxonApp(tester, bridge, platform: TargetPlatform.android);
    await tester.tap(find.text('Sign in'));
    await tester.pumpAndSettle();
    expect(find.text('Signing in…'), findsOneWidget);
    expect(find.text('Cancel'), findsNothing);
    bridge.completeMobileGate!.complete();
    await tester.pumpAndSettle();
    expect(find.byType(AppShell), findsOneWidget);
  });

  testWidgets('api_key_sign_in_offers_no_cancel', (tester) async {
    final bridge = FakeAxonBridge(authConfigValue: _apiKeyConfig)
      ..meValue = fakeMe()
      ..apiKeyGate = Completer<void>();
    await pumpAxonApp(tester, bridge);
    await tester.enterText(find.byType(TextField), 'local-secret');
    await tester.tap(find.text('Sign in'));
    await tester.pumpAndSettle();
    expect(find.text('Signing in…'), findsOneWidget);
    expect(find.text('Cancel'), findsNothing);
    bridge.apiKeyGate!.complete();
    await tester.pumpAndSettle();
    expect(find.byType(AppShell), findsOneWidget);
  });

  testWidgets('sign_out_offers_cancel_only_after_the_session_is_cleared', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meError = _disabled
      ..signOutGate = Completer<void>()
      ..signOutError = _storage;
    await pumpAxonApp(tester, bridge);
    await tester.tap(find.text('Sign out'));
    await tester.pumpAndSettle();
    expect(find.text('Signing out…'), findsOneWidget);
    expect(find.text('Cancel'), findsNothing);
    bridge.signOutGate!.complete();
    await tester.pumpAndSettle();
    expect(find.text('axon could not sign out'), findsOneWidget);
  });

  testWidgets('late_profile_after_sign_out_does_not_open_the_shell', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(role: UserRole.member, status: UserStatus.pending);
    await pumpAxonApp(tester, bridge);
    for (final finish in <void Function(Completer<BridgeMe>)>[
      (me) => me.complete(fakeMe()),
      (me) => me.completeError(
        const ApiError(kind: ApiErrorKind.notSignedIn, title: 'not signed in'),
      ),
    ]) {
      final me = Completer<BridgeMe>();
      bridge.meHandler = () => me.future;
      await tester.tap(find.text('Check status'));
      await tester.pump();
      await tester.tap(find.text('Sign out'));
      await tester.pumpAndSettle();
      expect(find.byType(SignInScreen), findsOneWidget);
      finish(me);
      await tester.pumpAndSettle();
      expect(find.byType(SignInScreen), findsOneWidget);
      expect(find.byType(ProblemAlert), findsNothing);

      bridge.meHandler = null;
      await tester.tap(find.text('Sign in'));
      await tester.pumpAndSettle();
      expect(find.text('Waiting for approval'), findsOneWidget);
    }
  });

  testWidgets(
    'late_shell_error_after_sign_out_does_not_claim_an_ended_session',
    (tester) async {
      final bridge = FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe()
        ..usersGate = Completer<void>()
        ..usersError = const ApiError(
          kind: ApiErrorKind.notSignedIn,
          title: 'not signed in',
        );
      await pumpAxonApp(tester, bridge);
      await tester.tap(find.byKey(const ValueKey('user-card')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Sign out'));
      await tester.pumpAndSettle();
      expect(find.byType(SignInScreen), findsOneWidget);
      bridge.usersGate!.complete();
      await tester.pumpAndSettle();
      expect(find.byType(ProblemAlert), findsNothing);
    },
  );

  testWidgets('change_server_names_a_storage_failure', (tester) async {
    final bridge = FakeAxonBridge()..signOutLocalError = _storage;
    await pumpAxonApp(tester, bridge);
    await tester.tap(find.text('Change'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(AxonTextField), 'https://new.example');
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    expect(
      find.text("axon could not use this device's secure storage. Try again."),
      findsOneWidget,
    );
    expect(
      find.text('axon could not be reached at that address.'),
      findsNothing,
    );
  });

  testWidgets('unknown_auth_mode_says_the_app_cannot_sign_in', (tester) async {
    await pumpAxonApp(
      tester,
      FakeAxonBridge(
        authConfigValue: const BridgeAuthConfig(mode: AuthMode.unknown),
      ),
    );
    expect(
      find.text(
        'This server uses a sign-in method that this version of the app does '
        'not support. Update the app, or change the server.',
      ),
      findsOneWidget,
    );
  });

  testWidgets(
    'sign_out_ends_the_session_generation_and_clears_the_pending_invite',
    (tester) async {
      final bridge = FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe();
      await pumpAxonApp(tester, bridge);
      final container = ProviderScope.containerOf(
        tester.element(find.byType(AxonApp)),
      );
      final controller = container.read(authControllerProvider.notifier);
      final gen = controller.sessionGeneration;
      container.read(pendingInviteProvider).set('axi_held');
      expect(container.read(pendingInviteProvider).isHeld, isTrue);
      await controller.signOut();
      await tester.pumpAndSettle();
      expect(controller.isCurrentSession(gen), isFalse);
      expect(container.read(pendingInviteProvider).isHeld, isFalse);
    },
  );

  testWidgets('changing_server_reports_a_dropped_invite', (tester) async {
    final bridge = FakeAxonBridge();
    await pumpAxonApp(tester, bridge);
    final container = ProviderScope.containerOf(
      tester.element(find.byType(AxonApp)),
    );
    final controller = container.read(authControllerProvider.notifier);
    container.read(pendingInviteProvider).set('axi_held');
    await controller.changeServer('https://axongw.local:44410');
    await tester.pumpAndSettle();
    expect(container.read(pendingInviteProvider).isHeld, isTrue);
    final sameState = container.read(authControllerProvider);
    expect(sameState, isA<AuthUnauthenticated>());
    expect((sameState as AuthUnauthenticated).inviteDropped, isFalse);

    await controller.changeServer('https://other.example');
    await tester.pumpAndSettle();
    expect(container.read(pendingInviteProvider).isHeld, isFalse);
    final changedState = container.read(authControllerProvider);
    expect(changedState, isA<AuthUnauthenticated>());
    expect((changedState as AuthUnauthenticated).inviteDropped, isTrue);
  });

  testWidgets(
    'late_pending_badge_error_after_sign_out_does_not_end_a_new_session',
    (tester) async {
      final gate = Completer<void>();
      var first = true;
      final bridge = FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe();
      bridge.usersHandler = ({search, status, page, pageSize}) async {
        if (first) {
          first = false;
          await gate.future;
          throw const ApiError(
            kind: ApiErrorKind.notSignedIn,
            title: 'not signed in',
          );
        }
        return BridgeUserPage(
          items: const [],
          total: BigInt.from(2),
          page: BigInt.one,
          pageSize: BigInt.one,
        );
      };
      await pumpAxonApp(tester, bridge);
      expect(bridge.calls.where((c) => c.startsWith('users:')), isNotEmpty);
      final container = ProviderScope.containerOf(
        tester.element(find.byType(AxonApp)),
      );
      final controller = container.read(authControllerProvider.notifier);
      await controller.signOut();
      await tester.pumpAndSettle();
      expect(find.byType(SignInScreen), findsOneWidget);

      await tester.tap(find.text('Sign in'));
      await tester.pumpAndSettle();
      expect(find.byType(AppShell), findsOneWidget);
      expect(container.read(authControllerProvider), isA<AuthAuthenticated>());

      gate.complete();
      await tester.pumpAndSettle();
      expect(find.byType(AppShell), findsOneWidget);
      expect(find.byType(ProblemAlert), findsNothing);
      expect(container.read(authControllerProvider), isA<AuthAuthenticated>());
    },
  );
}
