import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/main.dart';
import 'package:axon/ui/screens/invite_screen.dart';
import 'package:axon/ui/screens/pending_screen.dart';
import 'package:axon/ui/screens/sign_in_screen.dart';
import 'package:axon/ui/screens/team_detail_screen.dart';
import 'package:axon/ui/shell/app_shell.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:axon/ui/widgets/axon_button.dart';
import 'package:axon/ui/widgets/axon_dialog.dart';
import 'package:axon/ui/widgets/axon_input.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fakes/fake_axon_bridge.dart';
import 'support.dart';

const _scheme = 'io.github.asm2025.axon.dev';

void _setInitialRoute(WidgetTester tester, String route) {
  tester.binding.platformDispatcher.defaultRouteNameTestValue = route;
  addTearDown(tester.binding.platformDispatcher.clearDefaultRouteNameTestValue);
}

GoRouter _router(WidgetTester tester) =>
    GoRouter.of(tester.element(find.byType(Overlay).first));

String _path(WidgetTester tester) =>
    _router(tester).routerDelegate.currentConfiguration.uri.path;

Future<void> _pushRoute(WidgetTester tester, String location) async {
  await TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
      .handlePlatformMessage(
        SystemChannels.navigation.name,
        SystemChannels.navigation.codec.encodeMethodCall(
          MethodCall('pushRouteInformation', <String, Object?>{
            'location': location,
          }),
        ),
        (_) {},
      );
  await tester.pumpAndSettle();
}

List<String> _duplicatedTooltips(WidgetTester tester) {
  final hits = <String>[];
  bool visit(SemanticsNode node) {
    if (node.label.isNotEmpty && node.tooltip.isNotEmpty) {
      hits.add('${node.label} / ${node.tooltip}');
    }
    node.visitChildren(visit);
    return true;
  }

  visit(
    tester.binding.renderViews.first.owner!.semanticsOwner!.rootSemanticsNode!,
  );
  return hits;
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(useMemoryPreferences);

  testWidgets(
    'signed_out_new_user_deep_link_through_sign_in_and_pending_to_shell',
    (tester) async {
      const welcomeTeam = BridgeTeam(
        id: 'team-welcome',
        name: 'Welcome team',
        createdAt: '2026-01-01T00:00:00Z',
      );
      final bridge = FakeAxonBridge()
        ..signedIn = false
        ..meValue = fakeMe(
          id: 'user-new',
          displayName: 'New User',
          role: UserRole.member,
          status: UserStatus.pending,
          teams: const [],
        )
        ..invitePreviews['axi_welcome'] = const BridgeInvitePreview(
          teamId: 'team-welcome',
          teamName: 'Welcome team',
          expiresAt: '2099-01-01T00:00:00Z',
        )
        ..redeemValues['axi_welcome'] = const BridgeTeamMembership(
          team: welcomeTeam,
          role: TeamRole.member,
        );
      _setInitialRoute(tester, '$_scheme:/invite/axi_welcome');
      await pumpAxonApp(tester, bridge);
      expect(find.byType(SignInScreen), findsOneWidget);
      expect(find.byType(InviteScreen), findsNothing);

      await tester.tap(find.text('Sign in'));
      await tester.pumpAndSettle();
      expect(find.byType(InviteScreen), findsOneWidget);
      expect(find.text('Welcome team'), findsOneWidget);
      expect(bridge.calls, contains('inspectInvite:axi_welcome'));
      expect(find.text('Open in the app'), findsNothing);

      await tester.tap(find.widgetWithText(AxonButton, 'Join team'));
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('redeemInvite:axi_welcome'));
      expect(find.byType(PendingScreen), findsOneWidget);
      expect(find.text('You joined Welcome team.'), findsOneWidget);
      final all = await SharedPreferencesAsync().getAll();
      expect(
        all.values.where((v) => v.toString().contains('axi_welcome')),
        isEmpty,
      );

      bridge.meValue = fakeMe(
        id: 'user-new',
        displayName: 'New User',
        role: UserRole.member,
        status: UserStatus.active,
        teams: const [
          BridgeTeamMembership(team: welcomeTeam, role: TeamRole.member),
        ],
      );
      await tester.tap(find.widgetWithText(AxonButton, 'Check status'));
      await tester.pumpAndSettle();
      expect(find.byType(AppShell), findsOneWidget);
    },
  );

  testWidgets('warm_start_deep_link_opens_invite_screen_while_authenticated', (
    tester,
  ) async {
    const warmTeam = BridgeTeam(
      id: 'team-warm',
      name: 'Warm team',
      createdAt: '2026-01-01T00:00:00Z',
    );
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(
        id: 'user-1',
        displayName: 'Alice Admin',
        role: UserRole.member,
      )
      ..invitePreviews['axi_warm'] = const BridgeInvitePreview(
        teamId: 'team-warm',
        teamName: 'Warm team',
        expiresAt: '2099-01-01T00:00:00Z',
      )
      ..redeemValues['axi_warm'] = const BridgeTeamMembership(
        team: warmTeam,
        role: TeamRole.member,
      )
      ..teamDetails['team-warm'] = const BridgeTeamDetail(
        team: warmTeam,
        role: TeamRole.member,
        members: [
          BridgeTeamMember(
            userId: 'owner-1',
            displayName: 'Owner',
            email: 'owner@axongw.dev',
            status: UserStatus.active,
            role: TeamRole.owner,
            joinedAt: '2026-01-01T00:00:00Z',
          ),
          BridgeTeamMember(
            userId: 'user-1',
            displayName: 'Alice Admin',
            email: 'alice@axongw.dev',
            status: UserStatus.active,
            role: TeamRole.member,
            joinedAt: '2026-01-02T00:00:00Z',
          ),
        ],
      );
    await pumpAxonApp(tester, bridge);
    expect(find.byType(AppShell), findsOneWidget);

    await _pushRoute(tester, '$_scheme:/invite/axi_warm');
    expect(find.byType(InviteScreen), findsOneWidget);
    expect(find.text('Warm team'), findsOneWidget);
    expect(bridge.calls, contains('inspectInvite:axi_warm'));

    await tester.tap(find.widgetWithText(AxonButton, 'Join team'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('redeemInvite:axi_warm'));
    expect(_path(tester), '/teams/team-warm');
    expect(find.byType(TeamDetailScreen), findsOneWidget);
  });

  testWidgets('pending_screen_i_have_an_invite_redeems_and_stays_on_pending', (
    tester,
  ) async {
    const betaTeam = BridgeTeam(
      id: 'team-beta',
      name: 'Beta team',
      createdAt: '2026-01-01T00:00:00Z',
    );
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(
        id: 'user-p',
        displayName: 'Pending User',
        role: UserRole.member,
        status: UserStatus.pending,
        teams: const [],
      )
      ..invitePreviews['axi_paste'] = const BridgeInvitePreview(
        teamId: 'team-beta',
        teamName: 'Beta team',
        expiresAt: '2099-01-01T00:00:00Z',
      );
    bridge.redeemInviteHandler = (code) async {
      bridge.meValue = fakeMe(
        id: 'user-p',
        displayName: 'Pending User',
        role: UserRole.member,
        status: UserStatus.pending,
        teams: const [
          BridgeTeamMembership(team: betaTeam, role: TeamRole.member),
        ],
      );
      return const BridgeTeamMembership(team: betaTeam, role: TeamRole.member);
    };
    await pumpAxonApp(tester, bridge);
    expect(find.byType(PendingScreen), findsOneWidget);

    await tester.tap(find.widgetWithText(AxonButton, 'I have an invite'));
    await tester.pumpAndSettle();
    final dialog = find.byType(AxonDialog);
    await tester.enterText(
      find.descendant(of: dialog, matching: find.byType(TextField)),
      'https://axongw.local:44415/invite#axi_paste',
    );
    await tester.tap(
      find.descendant(
        of: dialog,
        matching: find.widgetWithText(AxonButton, 'Check invite'),
      ),
    );
    await tester.pumpAndSettle();
    expect(
      find.descendant(of: dialog, matching: find.text('Beta team')),
      findsOneWidget,
    );
    await tester.tap(
      find.descendant(
        of: dialog,
        matching: find.widgetWithText(AxonButton, 'Join team'),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byType(PendingScreen), findsOneWidget);
    expect(find.text('You joined Beta team.'), findsOneWidget);
    expect(find.text('Beta team'), findsOneWidget);
    expect(bridge.calls, contains('inspectInvite:axi_paste'));
    expect(bridge.calls, contains('redeemInvite:axi_paste'));
    expect(_path(tester), '/pending');
  });

  testWidgets('invite_screen_inspects_once_across_rebuilds', (tester) async {
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe(
        id: 'user-p',
        displayName: 'Pending User',
        role: UserRole.member,
        status: UserStatus.pending,
      )
      ..invitePreviews['axi_once'] = const BridgeInvitePreview(
        teamId: 'team-once',
        teamName: 'Once team',
        expiresAt: '2099-01-01T00:00:00Z',
      );
    await pumpAxonApp(tester, bridge);
    _router(tester).go('/invite/axi_once');
    await tester.pumpAndSettle();
    expect(find.byType(InviteScreen), findsOneWidget);
    expect(find.text('Once team'), findsOneWidget);
    expect(bridge.calls.where((c) => c == 'inspectInvite:axi_once').length, 1);

    final container = ProviderScope.containerOf(
      tester.element(find.byType(AxonApp)),
    );
    await container
        .read(themeControllerProvider.notifier)
        .setMode(ThemeMode.light);
    await tester.pumpAndSettle();
    await container
        .read(themeControllerProvider.notifier)
        .setMode(ThemeMode.dark);
    await tester.pumpAndSettle();
    tester.view.physicalSize = const Size(400, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpAndSettle();
    expect(bridge.calls.where((c) => c == 'inspectInvite:axi_once').length, 1);
  });

  testWidgets(
    'invite_invalid_error_shows_problem_alert_with_retry_and_cancel',
    (tester) async {
      const invalid = ApiError(
        kind: ApiErrorKind.problem,
        code: ErrorCode.inviteInvalid,
        title: 'Invalid invite',
        status: 400,
      );
      final bridge = FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          id: 'user-1',
          displayName: 'Alice Admin',
          role: UserRole.member,
        )
        ..inspectInviteError = invalid;
      await pumpAxonApp(tester, bridge);
      _router(tester).go('/invite/axi_bad');
      await tester.pumpAndSettle();
      expect(find.byType(InviteScreen), findsOneWidget);
      expect(
        find.text('This invite is not valid or has been revoked.'),
        findsOneWidget,
      );
      expect(find.text('Retry'), findsOneWidget);
      expect(find.text('Cancel'), findsOneWidget);

      bridge.inspectInviteError = null;
      bridge.invitePreviews['axi_bad'] = const BridgeInvitePreview(
        teamId: 'team-bad',
        teamName: 'Bad team',
        expiresAt: '2099-01-01T00:00:00Z',
      );
      await tester.tap(find.text('Retry'));
      await tester.pumpAndSettle();
      expect(find.text('Bad team'), findsOneWidget);
      expect(bridge.calls.where((c) => c == 'inspectInvite:axi_bad').length, 2);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(_path(tester), '/');

      await tester.pumpWidget(const SizedBox());
      await tester.pumpAndSettle();
      final pendingBridge = FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          id: 'user-p',
          displayName: 'Pending User',
          role: UserRole.member,
          status: UserStatus.pending,
        )
        ..inspectInviteError = invalid;
      await pumpAxonApp(tester, pendingBridge);
      _router(tester).go('/invite/axi_bad');
      await tester.pumpAndSettle();
      expect(
        find.text('This invite is not valid or has been revoked.'),
        findsOneWidget,
      );
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(_path(tester), '/pending');
    },
  );

  testWidgets('changing_server_clears_pending_invite_code', (tester) async {
    final bridge = FakeAxonBridge()
      ..signedIn = false
      ..meValue = fakeMe(
        id: 'user-1',
        displayName: 'Alice Admin',
        role: UserRole.member,
      );
    _setInitialRoute(tester, '$_scheme:/invite/axi_server_a');
    await pumpAxonApp(tester, bridge);
    expect(find.byType(SignInScreen), findsOneWidget);

    await tester.tap(find.text('Change'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(AxonTextField), 'https://other.example');
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    expect(
      find.text(
        'The invite was not kept when the server changed. Open the invite '
        'link again.',
      ),
      findsOneWidget,
    );

    await tester.tap(find.text('Sign in'));
    await tester.pumpAndSettle();
    expect(find.byType(AppShell), findsOneWidget);
    expect(_path(tester), '/');
    expect(bridge.calls.where((c) => c.startsWith('inspectInvite')), isEmpty);
    final all = await SharedPreferencesAsync().getAll();
    expect(
      all.values.where((v) => v.toString().contains('axi_server_a')),
      isEmpty,
    );
  });

  testWidgets('invite_screen_meets_accessibility_guidelines_in_both_themes', (
    tester,
  ) async {
    final handle = tester.ensureSemantics();
    for (final size in [const Size(360, 800), const Size(1280, 800)]) {
      final bridge = FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          id: 'user-1',
          displayName: 'Alice Admin',
          role: UserRole.member,
        )
        ..invitePreviews['axi_a11y'] = const BridgeInvitePreview(
          teamId: 'team-a11y',
          teamName: 'Accessible team',
          expiresAt: '2099-01-01T00:00:00Z',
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
      for (final path in ['/invite/axi_a11y', '/invite']) {
        _router(tester).go(path);
        await tester.pumpAndSettle();
        expect(find.byType(InviteScreen), findsOneWidget);
        for (final mode in [ThemeMode.light, ThemeMode.dark]) {
          await container.read(themeControllerProvider.notifier).setMode(mode);
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          await expectLater(tester, meetsGuideline(textContrastGuideline));
          await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
          if (size.width < 600) {
            await expectLater(tester, meetsGuideline(iOSTapTargetGuideline));
          }
          expect(_duplicatedTooltips(tester), isEmpty);
        }
      }
      await tester.pumpWidget(const SizedBox());
      await tester.pumpAndSettle();
    }
    handle.dispose();
  });

  testWidgets('pending_invite_join_opens_pending_when_the_refresh_fails', (
    tester,
  ) async {
    const team = BridgeTeam(
      id: 'team-refresh',
      name: 'Refresh team',
      createdAt: '2026-01-01T00:00:00Z',
    );
    BridgeMe me(List<BridgeTeamMembership> teams) => fakeMe(
      id: 'user-p',
      displayName: 'Pending User',
      role: UserRole.member,
      status: UserStatus.pending,
      teams: teams,
    );
    const joined = BridgeTeamMembership(team: team, role: TeamRole.member);
    final bridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = me(const []);
    // An invite works once, as on the server.
    var redeemed = false;
    bridge.redeemInviteHandler = (code) async {
      if (redeemed) {
        throw const ApiError(
          kind: ApiErrorKind.problem,
          code: ErrorCode.inviteInvalid,
          title: 'Invalid invite',
          status: 400,
        );
      }
      redeemed = true;
      bridge.meError = const ApiError(
        kind: ApiErrorKind.problem,
        code: ErrorCode.serviceUnavailable,
        title: 'Service unavailable',
        status: 503,
      );
      return joined;
    };
    await pumpAxonApp(tester, bridge);
    _router(tester).go('/invite/axi_refresh');
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(AxonButton, 'Join team'));
    await tester.pumpAndSettle();
    const unavailable =
        'The service is temporarily unavailable. Try again in a moment.';
    expect(_path(tester), '/pending');
    expect(find.byType(InviteScreen), findsNothing);
    expect(find.text('You joined Refresh team.'), findsOneWidget);
    expect(find.text(unavailable), findsOneWidget);

    bridge
      ..meError = null
      ..meValue = me(const [joined]);
    await tester.tap(find.widgetWithText(AxonButton, 'Check status'));
    await tester.pumpAndSettle();
    expect(find.text(unavailable), findsNothing);
    expect(find.text('Refresh team'), findsOneWidget);
    expect(
      bridge.calls.where((c) => c == 'redeemInvite:axi_refresh').length,
      1,
    );
  });
}
