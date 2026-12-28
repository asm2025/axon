import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/main.dart';
import 'package:axon/ui/screens/home_screen.dart';
import 'package:axon/ui/screens/profile_screen.dart';
import 'package:axon/ui/screens/sign_in_screen.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:axon/ui/widgets/axon_button.dart';
import 'package:axon/ui/widgets/axon_dialog.dart';
import 'package:axon/ui/widgets/problem_alert.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_axon_bridge.dart';
import 'support.dart';

GoRouter _router(WidgetTester tester) =>
    GoRouter.of(tester.element(find.byType(Overlay).first));

String _path(WidgetTester tester) =>
    _router(tester).routerDelegate.currentConfiguration.uri.path;

Future<void> _goProfile(WidgetTester tester) async {
  _router(tester).go('/profile');
  await tester.pumpAndSettle();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(useMemoryPreferences);

  testWidgets('home_shows_account_summary_and_navigates_to_tokens_and_teams', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(
        displayName: 'Alice Admin',
        email: 'alice@axongw.dev',
        role: UserRole.admin,
        teams: [fakeTeam('t1', 'Alpha team'), fakeTeam('t2', 'Beta team')],
      );
    await pumpAxonApp(tester, bridge);
    expect(find.byType(HomeScreen), findsOneWidget);
    final home = find.byType(HomeScreen);
    expect(
      find.descendant(of: home, matching: find.text('Alice Admin')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: home, matching: find.text('alice@axongw.dev')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: home, matching: find.text('admin')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: home, matching: find.text('active')),
      findsOneWidget,
    );
    expect(find.descendant(of: home, matching: find.text('●')), findsOneWidget);
    expect(
      find.descendant(of: home, matching: find.text('oidc')),
      findsOneWidget,
    );
    expect(find.descendant(of: home, matching: find.text('2')), findsOneWidget);

    await tester.tap(find.text('Create a gateway token'));
    await tester.pumpAndSettle();
    expect(_path(tester), '/tokens');

    _router(tester).go('/');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Create a team'));
    await tester.pumpAndSettle();
    expect(_path(tester), '/teams');

    _router(tester).go('/');
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(of: find.byType(HomeScreen), matching: find.text('2')),
    );
    await tester.pumpAndSettle();
    expect(_path(tester), '/teams');
  });

  testWidgets('home_in_api_key_mode_shows_local_key_and_api_key_mode', (
    tester,
  ) async {
    final bridge =
        FakeAxonBridge(
            authConfigValue: const BridgeAuthConfig(mode: AuthMode.apiKey),
          )
          ..signedIn = true
          ..meValue = fakeMe();
    await pumpAxonApp(tester, bridge);
    final home = find.byType(HomeScreen);
    expect(
      find.descendant(of: home, matching: find.text('Local key')),
      findsOneWidget,
    );
    expect(
      find.descendant(of: home, matching: find.text('api_key')),
      findsOneWidget,
    );
  });

  testWidgets(
    'profile_oidc_renders_identity_account_url_teams_and_danger_zone',
    (tester) async {
      final bridge = FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          accountUrl: 'https://idp.example/account',
          teams: [fakeTeam('team-1', 'Core team')],
        );
      await pumpAxonApp(tester, bridge);
      await _goProfile(tester);
      expect(find.byType(ProfileScreen), findsOneWidget);
      final profile = find.byType(ProfileScreen);
      expect(
        find.descendant(of: profile, matching: find.text('Alice Admin')),
        findsOneWidget,
      );
      expect(
        find.descendant(of: profile, matching: find.text('alice@axongw.dev')),
        findsOneWidget,
      );
      expect(
        find.descendant(of: profile, matching: find.text('Verified')),
        findsOneWidget,
      );
      expect(find.text('Delete my axon account'), findsOneWidget);

      await tester.tap(find.text('Manage account at identity provider'));
      await tester.pumpAndSettle();
      expect(
        bridge.calls,
        contains('openExternalUrl:https://idp.example/account'),
      );

      await tester.tap(find.text('Core team'));
      await tester.pumpAndSettle();
      expect(_path(tester), '/teams/team-1');
    },
  );

  testWidgets('profile_ignores_unsafe_account_url_scheme', (tester) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(accountUrl: 'javascript:alert(1)');
    await pumpAxonApp(tester, bridge);
    await _goProfile(tester);
    expect(find.text('Manage account at identity provider'), findsNothing);
  });

  testWidgets('profile_api_key_mode_hides_idp_fields_and_account_deletion', (
    tester,
  ) async {
    final bridge =
        FakeAxonBridge(
            authConfigValue: const BridgeAuthConfig(mode: AuthMode.apiKey),
          )
          ..signedIn = true
          ..meValue = fakeMe(accountUrl: 'https://idp.example/account');
    await pumpAxonApp(tester, bridge);
    await _goProfile(tester);
    expect(
      find.text(
        'This deployment uses one local key. There is no separate account to '
        'manage here.',
      ),
      findsOneWidget,
    );
    expect(find.text('Delete my axon account'), findsNothing);
    expect(find.text('Manage account at identity provider'), findsNothing);
  });

  testWidgets('delete_account_signs_out_cleanly_after_success', (tester) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(displayName: 'Alice Admin');
    await pumpAxonApp(tester, bridge);
    await _goProfile(tester);
    await tester.tap(find.widgetWithText(AxonButton, 'Delete my axon account'));
    await tester.pumpAndSettle();
    expect(find.byType(AxonDialog), findsOneWidget);
    await tester.enterText(
      find.descendant(
        of: find.byType(AxonDialog),
        matching: find.byType(TextField),
      ),
      'Alice Admin',
    );
    await tester.pump();
    await tester.tap(
      find.descendant(
        of: find.byType(AxonDialog),
        matching: find.widgetWithText(AxonButton, 'Delete my axon account'),
      ),
    );
    await tester.pumpAndSettle();
    final deleteIndex = bridge.calls.indexOf('deleteMe:Alice Admin');
    final signOutIndex = bridge.calls.indexOf('signOut:');
    expect(deleteIndex, greaterThanOrEqualTo(0));
    expect(signOutIndex, greaterThan(deleteIndex));
    expect(find.byType(SignInScreen), findsOneWidget);
  });

  testWidgets(
    'delete_account_sole_team_owner_names_blocking_teams_with_links',
    (tester) async {
      final bridge = FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          displayName: 'Alice Admin',
          teams: [fakeTeam('team-1', 'Core team')],
        )
        ..deleteMeError = const ApiError(
          kind: ApiErrorKind.problem,
          code: ErrorCode.soleTeamOwner,
          title: 'Sole team owner',
          status: 409,
          teams: ['team-1', 'unknown-uuid'],
        );
      await pumpAxonApp(tester, bridge);
      await _goProfile(tester);
      await tester.tap(
        find.widgetWithText(AxonButton, 'Delete my axon account'),
      );
      await tester.pumpAndSettle();
      await tester.enterText(
        find.descendant(
          of: find.byType(AxonDialog),
          matching: find.byType(TextField),
        ),
        'Alice Admin',
      );
      await tester.pump();
      await tester.tap(
        find.descendant(
          of: find.byType(AxonDialog),
          matching: find.widgetWithText(AxonButton, 'Delete my axon account'),
        ),
      );
      await tester.pumpAndSettle();
      expect(
        find.text(
          'Add another active owner to each team or delete the team first, '
          'then delete your account.',
        ),
        findsOneWidget,
      );
      final dialog = find.byType(AxonDialog);
      expect(
        find.descendant(of: dialog, matching: find.text('Core team')),
        findsOneWidget,
      );
      expect(
        find.descendant(of: dialog, matching: find.text('unknown-uuid')),
        findsOneWidget,
      );

      await tester.tap(
        find.descendant(of: dialog, matching: find.text('Core team')),
      );
      await tester.pumpAndSettle();
      expect(find.byType(AxonDialog), findsNothing);
      expect(_path(tester), '/teams/team-1');
    },
  );

  testWidgets('home_and_profile_meet_accessibility_guidelines_in_both_themes', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    for (final size in [const Size(360, 800), const Size(1280, 800)]) {
      final bridge = FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          accountUrl: 'https://idp.example/account',
          teams: [fakeTeam('team-1', 'Core team')],
        );
      await pumpAxonApp(
        tester,
        bridge,
        size: size,
        platform: size.width < 600
            ? TargetPlatform.android
            : TargetPlatform.windows,
      );
      final container = ProviderScope.containerOf(
        tester.element(find.byType(AxonApp)),
      );
      for (final path in ['/', '/profile']) {
        _router(tester).go(path);
        await tester.pumpAndSettle();
        for (final mode in [ThemeMode.light, ThemeMode.dark]) {
          await container.read(themeControllerProvider.notifier).setMode(mode);
          await tester.pumpAndSettle();
          await expectLater(tester, meetsGuideline(textContrastGuideline));
          await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
          if (size.width < 600) {
            await expectLater(tester, meetsGuideline(iOSTapTargetGuideline));
          }
        }
      }
      await tester.pumpWidget(const SizedBox());
      await tester.pumpAndSettle();
    }
    handle.dispose();
  });

  testWidgets('profile_clears_external_link_error_after_successful_retry', (
    tester,
  ) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(accountUrl: 'https://idp.example/account')
      ..openExternalUrlError = PlatformException(code: 'open_url_failed');
    await pumpAxonApp(tester, bridge);
    await _goProfile(tester);
    await tester.tap(find.text('Manage account at identity provider'));
    await tester.pumpAndSettle();
    expect(find.byType(ProblemAlert), findsOneWidget);
    expect(
      find.text('Sign-in could not be started. Try again.'),
      findsOneWidget,
    );

    bridge.openExternalUrlError = null;
    await tester.tap(find.text('Manage account at identity provider'));
    await tester.pumpAndSettle();
    expect(find.byType(ProblemAlert), findsNothing);
    expect(
      bridge.calls
          .where((c) => c == 'openExternalUrl:https://idp.example/account')
          .length,
      2,
    );
  });
}
