import 'dart:async';

import 'package:axon/auth/auth_controller.dart';
import 'package:axon/auth/auth_state.dart';
import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/main.dart';
import 'package:axon/ui/screens/sign_in_screen.dart';
import 'package:axon/ui/screens/tokens_screen.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:axon/ui/widgets/axon_button.dart';
import 'package:axon/ui/widgets/axon_dialog.dart';
import 'package:axon/ui/widgets/problem_alert.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fakes/fake_axon_bridge.dart';
import 'support.dart';

BridgeToken _token({
  String id = 't1',
  String name = 'ci-runner',
  String prefix = 'axk_1234',
  String? teamId,
  String? teamName,
  String? expiresAt,
  String? lastUsedAt,
}) => BridgeToken(
  id: id,
  name: name,
  prefix: prefix,
  teamId: teamId,
  teamName: teamName,
  expiresAt: expiresAt,
  lastUsedAt: lastUsedAt,
  createdAt: '2026-01-01T00:00:00Z',
);

FakeAxonBridge _bridge() => FakeAxonBridge()
  ..signedIn = true
  ..meValue = fakeMe(role: UserRole.member);

GoRouter _router(WidgetTester tester) =>
    GoRouter.of(tester.element(find.byType(Overlay).first));

Future<void> _goTokens(WidgetTester tester) async {
  _router(tester).go('/tokens');
  await tester.pumpAndSettle();
}

Finder _dialogButton(String label) => find.descendant(
  of: find.byType(AxonDialog),
  matching: find.widgetWithText(AxonButton, label),
);

Future<void> _openCreate(WidgetTester tester) async {
  await tester.tap(find.widgetWithText(AxonButton, 'Create token'));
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

  testWidgets('tokens_lists_masked_prefixes_expired_badge_and_never_values', (
    tester,
  ) async {
    final bridge = _bridge()
      ..tokensValue = [
        _token(),
        _token(
          id: 't2',
          name: 'old-runner',
          prefix: 'axk_old',
          expiresAt: '2020-01-01T00:00:00Z',
          lastUsedAt: '2024-01-02T03:04:05Z',
        ),
      ];
    await pumpAxonApp(tester, bridge);
    await _goTokens(tester);
    expect(find.byType(TokensScreen), findsOneWidget);
    expect(find.text('axk_1234••••'), findsOneWidget);
    expect(find.text('axk_old••••'), findsOneWidget);
    expect(find.text('Expired'), findsOneWidget);
    expect(find.text('▲'), findsOneWidget);
    expect(find.text('Never'), findsNWidgets(2));
    expect(find.text('axk_secret'), findsNothing);
  });

  testWidgets('tokens_error_shows_problem_alert_and_retries', (tester) async {
    final bridge = _bridge()
      ..tokensValue = [_token()]
      ..tokensError = const ApiError(
        kind: ApiErrorKind.problem,
        code: ErrorCode.serviceUnavailable,
        title: 'Service unavailable',
        status: 503,
      );
    await pumpAxonApp(tester, bridge);
    await _goTokens(tester);
    expect(find.byType(ProblemAlert), findsOneWidget);
    expect(find.text('Retry'), findsOneWidget);
    expect(bridge.calls.where((c) => c == 'tokens').length, 1);
    await tester.pump(const Duration(seconds: 10));
    await tester.pumpAndSettle();
    expect(bridge.calls.where((c) => c == 'tokens').length, 1);

    bridge.tokensError = null;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(find.text('axk_1234••••'), findsOneWidget);
    expect(bridge.calls.where((c) => c == 'tokens').length, 2);
  });

  testWidgets(
    'late_token_errors_after_sign_out_show_no_alert_or_session_ended_banner',
    (tester) async {
      final bridge = _bridge()
        ..tokensGate = Completer<void>()
        ..tokensError = const ApiError(
          kind: ApiErrorKind.notSignedIn,
          title: 'not signed in',
        );
      await pumpAxonApp(tester, bridge);
      _router(tester).go('/tokens');
      await tester.pump();
      await tester.pump();
      expect(bridge.calls.where((c) => c == 'tokens').length, 1);
      final container = ProviderScope.containerOf(
        tester.element(find.byType(AxonApp)),
      );
      final controller = container.read(authControllerProvider.notifier);
      await controller.signOut();
      await tester.pumpAndSettle();
      bridge.tokensGate!.complete();
      await tester.pumpAndSettle();
      expect(find.byType(SignInScreen), findsOneWidget);
      expect(find.byType(ProblemAlert), findsNothing);
      final state = container.read(authControllerProvider);
      expect(state, isA<AuthUnauthenticated>());
      expect((state as AuthUnauthenticated).sessionEnded, isFalse);

      await tester.pumpWidget(const SizedBox());
      await tester.pumpAndSettle();

      final revokeBridge = _bridge()
        ..tokensValue = [_token()]
        ..revokeTokenGate = Completer<void>()
        ..revokeTokenError = const ApiError(
          kind: ApiErrorKind.notSignedIn,
          title: 'not signed in',
        );
      await pumpAxonApp(tester, revokeBridge);
      await _goTokens(tester);
      await tester.tap(find.text('Revoke'));
      await tester.pumpAndSettle();
      await tester.tap(_dialogButton('Revoke'));
      await tester.pump();
      expect(revokeBridge.calls, contains('revokeToken:t1'));
      final container2 = ProviderScope.containerOf(
        tester.element(find.byType(AxonApp)),
      );
      final controller2 = container2.read(authControllerProvider.notifier);
      await controller2.signOut();
      await tester.pumpAndSettle();
      revokeBridge.revokeTokenGate!.complete();
      await tester.pumpAndSettle();
      expect(find.byType(SignInScreen), findsOneWidget);
      expect(find.byType(ProblemAlert), findsNothing);
      final state2 = container2.read(authControllerProvider);
      expect(state2, isA<AuthUnauthenticated>());
      expect((state2 as AuthUnauthenticated).sessionEnded, isFalse);
    },
  );

  testWidgets('tokens_create_validates_name_and_custom_expiry', (tester) async {
    final bridge = _bridge();
    await pumpAxonApp(tester, bridge);
    await _goTokens(tester);
    await _openCreate(tester);
    final dialog = find.byType(AxonDialog);

    await tester.tap(_dialogButton('Create token'));
    await tester.pump();
    expect(find.text('Enter a name of 1 to 100 characters.'), findsOneWidget);
    expect(bridge.calls.where((c) => c.startsWith('createToken')), isEmpty);

    await tester.enterText(
      find.descendant(of: dialog, matching: find.byType(TextField)),
      'x' * 101,
    );
    await tester.tap(_dialogButton('Create token'));
    await tester.pump();
    expect(find.text('Enter a name of 1 to 100 characters.'), findsOneWidget);
    expect(bridge.calls.where((c) => c.startsWith('createToken')), isEmpty);

    await tester.enterText(
      find.descendant(of: dialog, matching: find.byType(TextField)),
      'ci-runner',
    );
    await tester.tap(
      find.descendant(of: dialog, matching: find.text('Custom')),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Choose date and time'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Switch to input'));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.descendant(
        of: find.byType(DatePickerDialog),
        matching: find.byType(TextField),
      ),
      '01/01/2020',
    );
    await tester.tap(
      find.descendant(
        of: find.byType(DatePickerDialog),
        matching: find.text('OK'),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byType(TimePickerDialog), findsOneWidget);
    await tester.tap(
      find.descendant(
        of: find.byType(TimePickerDialog),
        matching: find.text('OK'),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(_dialogButton('Create token'));
    await tester.pumpAndSettle();
    expect(find.text('Choose a time in the future.'), findsOneWidget);
    expect(bridge.calls.where((c) => c.startsWith('createToken')), isEmpty);
  });

  testWidgets('closing_token_reveal_wipes_secret_and_never_persists', (
    tester,
  ) async {
    const secret = 'axk_reveal_secret_value';
    final bridge = _bridge()
      ..createdTokenValue = const BridgeCreatedToken(
        token: BridgeToken(
          id: 't1',
          name: 'ci-runner',
          prefix: 'axk_1234',
          createdAt: '2026-01-01T00:00:00Z',
        ),
        secret: secret,
      );
    await pumpAxonApp(tester, bridge);
    await _goTokens(tester);
    await _openCreate(tester);
    final dialog = find.byType(AxonDialog);
    await tester.enterText(
      find.descendant(of: dialog, matching: find.byType(TextField)),
      'ci-runner',
    );
    await tester.tap(
      find.descendant(of: dialog, matching: find.text('30 days')),
    );
    await tester.pump();
    final before = DateTime.now().toUtc();
    await tester.tap(_dialogButton('Create token'));
    await tester.pumpAndSettle();

    final createCall = bridge.calls.firstWhere(
      (c) => c.startsWith('createToken:ci-runner::'),
    );
    final iso = createCall.substring('createToken:ci-runner::'.length);
    final expiresAt = DateTime.tryParse(iso);
    expect(expiresAt, isNotNull);
    expect(expiresAt!.toUtc().isAfter(before), isTrue);
    expect(
      expiresAt.toUtc().isBefore(before.add(const Duration(days: 31))),
      isTrue,
    );

    expect(find.text('Shown once'), findsOneWidget);
    expect(find.textContaining(secret), findsOneWidget);

    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.textContaining(secret), findsOneWidget);
    await tester.tapAt(const Offset(4, 4));
    await tester.pumpAndSettle();
    expect(find.textContaining(secret), findsOneWidget);

    await tester.tap(_dialogButton('Done'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 40));
    expect(find.byType(TextField), findsNothing);
    await tester.pumpAndSettle();
    expect(find.byType(AxonDialog), findsNothing);
    expect(find.textContaining(secret), findsNothing);

    final all = await SharedPreferencesAsync().getAll();
    expect(all.values.where((v) => v.toString().contains(secret)), isEmpty);
    expect(
      all.values.where((v) => v.toString().contains('axk_reveal')),
      isEmpty,
    );
  });

  testWidgets('tokens_create_surfaces_token_limit_reached_error', (
    tester,
  ) async {
    final bridge = _bridge()
      ..createTokenError = const ApiError(
        kind: ApiErrorKind.problem,
        code: ErrorCode.tokenLimitReached,
        title: 'Token limit reached',
        status: 409,
      );
    await pumpAxonApp(tester, bridge);
    await _goTokens(tester);
    await _openCreate(tester);
    await tester.enterText(
      find.descendant(
        of: find.byType(AxonDialog),
        matching: find.byType(TextField),
      ),
      'ci-runner',
    );
    await tester.tap(_dialogButton('Create token'));
    await tester.pumpAndSettle();
    expect(
      find.text('You have reached the limit of gateway tokens.'),
      findsOneWidget,
    );
    expect(find.byType(AxonDialog), findsOneWidget);
  });

  testWidgets('tokens_revoke_confirms_and_invalidates_list', (tester) async {
    final bridge = _bridge()..tokensValue = [_token()];
    await pumpAxonApp(tester, bridge);
    await _goTokens(tester);
    await tester.tap(find.text('Revoke'));
    await tester.pumpAndSettle();
    expect(find.byType(AxonDialog), findsOneWidget);
    expect(
      find.text(
        'Revoke “ci-runner” (axk_1234••••)? Requests using it stop working at once.',
      ),
      findsOneWidget,
    );
    await tester.tap(_dialogButton('Revoke'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('revokeToken:t1'));
    expect(find.text('axk_1234••••'), findsNothing);
    expect(find.text('Revoked “ci-runner”.'), findsOneWidget);
    expect(bridge.calls.where((c) => c == 'tokens').length, 2);
  });

  testWidgets(
    'tokens_renders_cleanly_at_360px_and_1280px_and_meets_accessibility',
    (tester) async {
      final handle = tester.ensureSemantics();
      for (final size in [const Size(360, 800), const Size(1280, 800)]) {
        final bridge = _bridge()
          ..tokensValue = [
            _token(),
            _token(
              id: 't2',
              name: 'old-runner',
              prefix: 'axk_old',
              expiresAt: '2020-01-01T00:00:00Z',
            ),
          ];
        await pumpAxonApp(
          tester,
          bridge,
          size: size,
          platform: size.width < 600
              ? TargetPlatform.android
              : TargetPlatform.windows,
        );
        await _goTokens(tester);
        expect(tester.takeException(), isNull);
        if (size.width < 600) {
          expect(find.byKey(const ValueKey('tokens-list')), findsOneWidget);
        } else {
          expect(find.byKey(const ValueKey('tokens-table')), findsOneWidget);
        }
        final container = ProviderScope.containerOf(
          tester.element(find.byType(AxonApp)),
        );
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
        await tester.pumpWidget(const SizedBox());
        await tester.pumpAndSettle();
      }
      handle.dispose();
    },
  );

  testWidgets('tokens_table_headers_align_with_cells_at_1280', (tester) async {
    final bridge = _bridge()
      ..tokensValue = [
        _token(
          expiresAt: '2099-01-01T00:00:00Z',
          lastUsedAt: '2026-12-27T08:15:00Z',
        ),
      ];
    await pumpAxonApp(tester, bridge, size: const Size(1280, 800));
    await _goTokens(tester);
    double left(Finder finder) => tester.getTopLeft(finder).dx;
    double right(Finder finder) => tester.getTopRight(finder).dx;
    expect(
      left(find.byKey(const ValueKey('token-name-t1'))),
      closeTo(left(find.text('NAME')), 1),
    );
    expect(
      left(find.byKey(const ValueKey('token-prefix-t1'))),
      closeTo(left(find.text('TOKEN')), 1),
    );
    expect(
      right(find.byKey(const ValueKey('token-expires-t1'))),
      closeTo(right(find.text('EXPIRES')), 1),
    );
    expect(
      right(find.byKey(const ValueKey('token-lastused-t1'))),
      closeTo(right(find.text('LAST USED')), 1),
    );
  });

  testWidgets('in_flight_token_create_ignores_escape_and_barrier', (
    tester,
  ) async {
    final bridge = _bridge()..createTokenGate = Completer<void>();
    await pumpAxonApp(tester, bridge);
    await _goTokens(tester);
    await _openCreate(tester);
    await tester.enterText(
      find.descendant(
        of: find.byType(AxonDialog),
        matching: find.byType(TextField),
      ),
      'ci-runner',
    );
    await tester.tap(_dialogButton('Create token'));
    await tester.pump();
    expect(
      find.descendant(
        of: find.byType(AxonDialog),
        matching: find.text('Creating…'),
      ),
      findsOneWidget,
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.byType(AxonDialog), findsOneWidget);
    await tester.tapAt(const Offset(4, 4));
    await tester.pumpAndSettle();
    expect(find.byType(AxonDialog), findsOneWidget);
    bridge.createTokenGate!.complete();
    await tester.pumpAndSettle();
    expect(find.text('Shown once'), findsOneWidget);
    expect(find.textContaining('axk_1a2b3c4d_secret'), findsOneWidget);
  });

  testWidgets('tokens_shows_personal_and_team_owners_in_table_and_phone_list', (
    tester,
  ) async {
    final tokens = [
      _token(
        id: 't1',
        name: 'laptop',
        prefix: 'axk_personal',
        teamId: null,
        teamName: null,
      ),
      _token(
        id: 't2',
        name: 'ci',
        prefix: 'axk_team',
        teamId: 'team-core',
        teamName: 'Core platform',
      ),
    ];
    final tableBridge = _bridge()..tokensValue = tokens;
    await pumpAxonApp(tester, tableBridge, size: const Size(1280, 800));
    await _goTokens(tester);
    expect(find.text('OWNER'), findsOneWidget);
    final ownerHeaderLeft = tester.getTopLeft(find.text('OWNER')).dx;
    final personalCell = find.byKey(const ValueKey('token-owner-t1'));
    final teamCell = find.byKey(const ValueKey('token-owner-t2'));
    expect(personalCell, findsOneWidget);
    expect(teamCell, findsOneWidget);
    expect(tester.widget<Text>(personalCell).data, 'Personal');
    expect(tester.widget<Text>(teamCell).data, 'Core platform');
    expect(tester.getTopLeft(personalCell).dx, closeTo(ownerHeaderLeft, 1));
    expect(tester.getTopLeft(teamCell).dx, closeTo(ownerHeaderLeft, 1));
    await tester.pumpWidget(const SizedBox());
    await tester.pumpAndSettle();

    final handle = tester.ensureSemantics();
    final phoneBridge = _bridge()..tokensValue = tokens;
    await pumpAxonApp(
      tester,
      phoneBridge,
      size: const Size(360, 800),
      platform: TargetPlatform.android,
    );
    await _goTokens(tester);
    expect(find.byKey(const ValueKey('tokens-list')), findsOneWidget);
    expect(find.text('OWNER'), findsNWidgets(2));
    expect(find.text('Personal'), findsOneWidget);
    expect(find.text('Core platform'), findsOneWidget);
    final container = ProviderScope.containerOf(
      tester.element(find.byType(AxonApp)),
    );
    for (final mode in [ThemeMode.light, ThemeMode.dark]) {
      await container.read(themeControllerProvider.notifier).setMode(mode);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      await expectLater(tester, meetsGuideline(textContrastGuideline));
      await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
      await expectLater(tester, meetsGuideline(iOSTapTargetGuideline));
    }
    handle.dispose();
  });

  testWidgets('tokens_create_offers_a_team_joined_in_another_client', (
    tester,
  ) async {
    final joined = fakeTeam('team-joined-00000000', 'Joined elsewhere');
    var teams = <BridgeTeamMembership>[];
    final bridge = _bridge()
      ..meHandler = (() async => fakeMe(role: UserRole.member, teams: teams))
      ..tokensValue = [];
    await pumpAxonApp(tester, bridge);
    await _goTokens(tester);
    teams = [joined];
    await _openCreate(tester);
    expect(
      find.descendant(
        of: find.byType(AxonDialog),
        matching: find.text('Joined elsewhere'),
      ),
      findsOneWidget,
    );
  });

  testWidgets(
    'tokens_create_defaults_to_personal_submits_selected_team_and_refreshes_on_404',
    (tester) async {
      const longName = 'Core platform team with a long shared name for phones';
      final coreA = fakeTeam('01950000-0000-7000-8000-000000000011', longName);
      final coreB = fakeTeam('01950000-0000-7000-8000-000000000022', longName);
      final infra = fakeTeam('team-infra-00000000', 'Infra');
      var currentTeams = [coreA, coreB, infra];
      final bridge = _bridge()
        ..meValue = null
        ..meHandler = (() async =>
            fakeMe(role: UserRole.member, teams: currentTeams))
        ..tokensValue = [];
      bridge.createTokenHandler =
          ({required String name, String? teamId, String? expiresAt}) async {
            if (teamId == coreA.team.id) {
              currentTeams = [coreB, infra];
              bridge.tokensValue = [];
              throw const ApiError(
                kind: ApiErrorKind.problem,
                code: ErrorCode.notFound,
                title: 'Not found',
                status: 404,
              );
            }
            return BridgeCreatedToken(
              token: BridgeToken(
                id: 'created-${bridge.calls.length}',
                name: name,
                prefix: 'axk_1234',
                teamId: teamId,
                teamName: teamId == infra.team.id ? 'Infra' : null,
                createdAt: '2026-01-01T00:00:00Z',
              ),
              secret: 'axk_secret_$name',
            );
          };

      final handle = tester.ensureSemantics();
      bool selectedButton(String label) => find
          .byWidgetPredicate(
            (w) =>
                w is Semantics &&
                w.properties.label == label &&
                w.properties.selected == true,
          )
          .evaluate()
          .isNotEmpty;
      Future<void> pumpUntil(bool Function() done) async {
        for (var i = 0; i < 100 && !done(); i++) {
          await tester.pump(const Duration(milliseconds: 10));
        }
        await tester.pumpAndSettle();
      }

      await pumpAxonApp(tester, bridge);
      await _goTokens(tester);
      await _openCreate(tester);
      final dialog = find.byType(AxonDialog);
      expect(selectedButton('Personal'), isTrue);
      expect(find.text('00000011 · $longName'), findsOneWidget);
      expect(find.text('00000022 · $longName'), findsOneWidget);
      expect(find.text('Infra'), findsOneWidget);

      await tester.enterText(
        find.descendant(of: dialog, matching: find.byType(TextField)),
        'personal-ci',
      );
      await tester.tap(_dialogButton('Create token'));
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('createToken:personal-ci::'));
      await tester.tap(_dialogButton('Done'));
      await tester.pumpAndSettle();

      await _openCreate(tester);
      expect(selectedButton('Personal'), isTrue);
      await tester.enterText(
        find.descendant(of: dialog, matching: find.byType(TextField)),
        'infra-ci',
      );
      await tester.tap(
        find.descendant(of: dialog, matching: find.text('Infra')),
      );
      await tester.pump();
      expect(selectedButton('Infra'), isTrue);
      expect(selectedButton('Personal'), isFalse);
      await tester.tap(_dialogButton('Create token'));
      await tester.pumpAndSettle();
      expect(
        bridge.calls,
        contains('createToken:infra-ci:team-infra-00000000:'),
      );
      await tester.tap(_dialogButton('Done'));
      await tester.pumpAndSettle();

      await _openCreate(tester);
      await tester.enterText(
        find.descendant(of: dialog, matching: find.byType(TextField)),
        'core-ci',
      );
      await tester.tap(
        find.descendant(
          of: dialog,
          matching: find.text('00000011 · $longName'),
        ),
      );
      await tester.pump();
      final meBefore = bridge.calls.where((c) => c == 'me').length;
      final tokensBefore = bridge.calls.where((c) => c == 'tokens').length;
      await tester.tap(_dialogButton('Create token'));
      await pumpUntil(() => find.byType(ProblemAlert).evaluate().isNotEmpty);
      expect(find.byType(ProblemAlert), findsOneWidget);
      expect(
        find.text('The item was not found. It may have been removed.'),
        findsOneWidget,
      );
      await pumpUntil(
        () =>
            bridge.calls.where((c) => c == 'me').length > meBefore &&
            bridge.calls.where((c) => c == 'tokens').length > tokensBefore,
      );
      expect(
        bridge.calls.where((c) => c == 'me').length,
        greaterThan(meBefore),
      );
      expect(
        bridge.calls.where((c) => c == 'tokens').length,
        greaterThan(tokensBefore),
      );
      await pumpUntil(() => selectedButton('Personal'));
      expect(selectedButton('Personal'), isTrue);
      expect(find.text('00000011 · $longName'), findsNothing);

      await tester.tap(_dialogButton('Create token'));
      await pumpUntil(
        () =>
            bridge.calls.where((c) => c == 'createToken:core-ci::').isNotEmpty,
      );
      expect(bridge.calls, contains('createToken:core-ci::'));
      expect(
        bridge.calls
            .where((c) => c == 'createToken:core-ci:${coreA.team.id}:')
            .length,
        1,
      );
      handle.dispose();

      await tester.pumpWidget(const SizedBox());
      await tester.pumpAndSettle();

      final phoneHandle = tester.ensureSemantics();
      final phoneBridge = _bridge()
        ..meValue = fakeMe(role: UserRole.member, teams: [coreA, coreB]);
      await pumpAxonApp(
        tester,
        phoneBridge,
        size: const Size(360, 800),
        platform: TargetPlatform.android,
      );
      await _goTokens(tester);
      await _openCreate(tester);
      expect(tester.takeException(), isNull);
      expect(find.text('00000011 · $longName'), findsOneWidget);
      expect(find.text('00000022 · $longName'), findsOneWidget);
      final container = ProviderScope.containerOf(
        tester.element(find.byType(AxonApp)),
      );
      for (final mode in [ThemeMode.light, ThemeMode.dark]) {
        await container.read(themeControllerProvider.notifier).setMode(mode);
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        await expectLater(tester, meetsGuideline(textContrastGuideline));
        await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
        await expectLater(tester, meetsGuideline(iOSTapTargetGuideline));
      }
      phoneHandle.dispose();
    },
  );
}
