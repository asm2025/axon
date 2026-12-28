import 'dart:async';

import 'package:axon/auth/auth_controller.dart';
import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/main.dart';
import 'package:axon/providers/session_fetch.dart';
import 'package:axon/services/axon_bridge.dart';
import 'package:axon/services/preferences.dart';
import 'package:axon/ui/screens/disabled_screen.dart';
import 'package:axon/ui/screens/team_detail_screen.dart';
import 'package:axon/ui/screens/teams_screen.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:axon/ui/widgets/axon_button.dart';
import 'package:axon/ui/widgets/axon_dialog.dart';
import 'package:axon/ui/widgets/invite_redemption_controller.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fakes/fake_axon_bridge.dart';
import 'support.dart';

const _teamId = 'team-1';

BridgeTeam _team(String id, String name) =>
    BridgeTeam(id: id, name: name, createdAt: '2026-01-01T00:00:00Z');

BridgeTeamMember _member(
  String id, {
  String? name,
  String? email,
  UserStatus status = UserStatus.active,
  TeamRole role = TeamRole.member,
}) => BridgeTeamMember(
  userId: id,
  displayName: name ?? id,
  email: email ?? '$id@axongw.dev',
  status: status,
  role: role,
  joinedAt: '2026-02-01T00:00:00Z',
);

BridgeTeamDetail _detail({
  String id = _teamId,
  String name = 'Core team',
  TeamRole role = TeamRole.owner,
  List<BridgeTeamMember>? members,
}) => BridgeTeamDetail(
  team: _team(id, name),
  role: role,
  members:
      members ??
      [
        _member('self-1', name: 'Alice Admin', role: TeamRole.owner),
        _member('owner-2', name: 'Other Owner', role: TeamRole.owner),
        _member('member-1', name: 'Member One'),
      ],
);

FakeAxonBridge _bridge() => FakeAxonBridge()
  ..signedIn = true
  ..meValue = fakeMe(
    id: 'self-1',
    displayName: 'Alice Admin',
    role: UserRole.member,
    teams: [fakeTeam(_teamId, 'Core team')],
  );

GoRouter _router(WidgetTester tester) =>
    GoRouter.of(tester.element(find.byType(Overlay).first));

String _path(WidgetTester tester) =>
    _router(tester).routerDelegate.currentConfiguration.uri.path;

Finder _dialog() => find.byType(AxonDialog);

Finder _dialogButton(String label) => find.descendant(
  of: _dialog(),
  matching: find.widgetWithText(AxonButton, label),
);

Future<void> _openTeams(WidgetTester tester) async {
  _router(tester).go('/teams');
  await tester.pumpAndSettle();
}

Future<void> _openTeam(WidgetTester tester, String id) async {
  _router(tester).go('/teams/$id');
  await tester.pumpAndSettle();
}

int _count(FakeAxonBridge bridge, String call) =>
    bridge.calls.where((c) => c == call).length;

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

  testWidgets('teams_list_creates_team_navigates_to_detail_and_refreshes_me', (
    tester,
  ) async {
    final bridge = _bridge()
      ..teamsValue = [
        BridgeTeamMembership(
          team: _team('t1', 'Alpha team'),
          role: TeamRole.member,
        ),
      ]
      ..teamDetails['team-new'] = _detail(
        id: 'team-new',
        name: 'Core',
        members: [_member('self-1', name: 'Alice Admin', role: TeamRole.owner)],
      );
    await pumpAxonApp(tester, bridge);
    await _openTeams(tester);
    expect(find.byType(TeamsScreen), findsOneWidget);
    expect(find.text('Alpha team'), findsOneWidget);
    final meBefore = _count(bridge, 'me');

    await tester.tap(find.widgetWithText(AxonButton, 'Create team'));
    await tester.pumpAndSettle();
    expect(_dialog(), findsOneWidget);
    await tester.tap(_dialogButton('Create team'));
    await tester.pump();
    expect(find.text('Enter a name of 1 to 100 characters.'), findsOneWidget);
    expect(bridge.calls.where((c) => c.startsWith('createTeam')), isEmpty);

    await tester.enterText(
      find.descendant(of: _dialog(), matching: find.byType(TextField)),
      'Core',
    );
    await tester.tap(_dialogButton('Create team'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('createTeam:Core'));
    expect(_path(tester), '/teams/team-new');
    expect(find.byType(TeamDetailScreen), findsOneWidget);
    expect(_count(bridge, 'me'), greaterThan(meBefore));
  });

  testWidgets('team_detail_member_hides_owner_actions_and_can_leave', (
    tester,
  ) async {
    final bridge = _bridge()
      ..teamDetails[_teamId] = _detail(
        role: TeamRole.member,
        members: [
          _member('owner-1', name: 'Owner', role: TeamRole.owner),
          _member('self-1', name: 'Alice Admin'),
        ],
      );
    await pumpAxonApp(tester, bridge);
    await _openTeam(tester, _teamId);
    expect(find.byType(TeamDetailScreen), findsOneWidget);
    expect(find.text('Rename'), findsNothing);
    expect(find.text('Invite member'), findsNothing);
    expect(find.text('OPEN INVITES'), findsNothing);
    expect(find.text('DANGER ZONE'), findsNothing);
    expect(find.text('Leave team'), findsOneWidget);

    await tester.tap(find.widgetWithText(AxonButton, 'Leave team'));
    await tester.pumpAndSettle();
    expect(find.byType(AxonDialog), findsOneWidget);
    expect(
      find.text('Leave Core team? You lose access to it at once.'),
      findsOneWidget,
    );
    final meBefore = _count(bridge, 'me');
    await tester.tap(_dialogButton('Leave team'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('removeMember:team-1:self-1'));
    expect(_path(tester), '/teams');
    expect(_count(bridge, 'me'), greaterThan(meBefore));
    await tester.pumpAndSettle();
    expect(_count(bridge, 'team:$_teamId'), 1);
  });

  test('invite_redemption_controller_dedupes_inspect_and_hides_code', () async {
    final containerBridge = FakeAxonBridge()
      ..signedIn = true
      ..meValue = fakeMe();
    final container = ProviderContainer(
      retry: noProviderRetry,
      overrides: [
        bridgeProvider.overrideWithValue(containerBridge),
        appConfigProvider.overrideWithValue(
          const AppConfig(
            env: AppEnv.development,
            defaultApiBaseUrl: 'https://axongw.local:44410',
          ),
        ),
      ],
    );
    addTearDown(container.dispose);
    container.listen(authControllerProvider, (_, _) {});
    for (var i = 0; i < 20; i++) {
      await Future<void>.delayed(Duration.zero);
    }
    final auth = container.read(authControllerProvider.notifier);
    final flow = InviteRedemptionController(
      bridge: containerBridge,
      controller: auth,
    );
    final first = flow.inspect('axi_same');
    final second = flow.inspect('axi_same');
    await first;
    await second;
    expect(flow.phase, InviteRedemptionPhase.ready);
    expect(
      containerBridge.calls.where((c) => c == 'inspectInvite:axi_same').length,
      1,
    );
    await flow.inspect('axi_same');
    expect(
      containerBridge.calls.where((c) => c == 'inspectInvite:axi_same').length,
      1,
    );
    expect(flow.toString(), isNot(contains('axi_same')));
    flow.dispose();
  });

  testWidgets(
    'join_with_invite_inspects_each_code_once_and_can_retry_a_failure',
    (tester) async {
      final bridge = _bridge()
        ..teamsValue = []
        ..teamDetails['team-9'] = _detail(
          id: 'team-9',
          name: 'Beta team',
          role: TeamRole.member,
          members: [
            _member('o', name: 'Owner', role: TeamRole.owner),
            _member('self-1', name: 'Alice Admin'),
          ],
        )
        ..redeemValues['axi_good'] = BridgeTeamMembership(
          team: _team('team-9', 'Beta team'),
          role: TeamRole.member,
        )
        ..inspectInviteHandler = (code) async {
          if (code == 'axi_bad') {
            throw const ApiError(
              kind: ApiErrorKind.problem,
              code: ErrorCode.inviteInvalid,
              title: 'Invalid invite',
              status: 400,
            );
          }
          return const BridgeInvitePreview(
            teamId: 'team-9',
            teamName: 'Beta team',
            expiresAt: '2099-01-01T00:00:00Z',
          );
        };
      await pumpAxonApp(tester, bridge);
      await _openTeams(tester);
      await tester.tap(find.widgetWithText(AxonButton, 'Join with invite'));
      await tester.pumpAndSettle();
      expect(_dialog(), findsOneWidget);

      await tester.enterText(
        find.descendant(of: _dialog(), matching: find.byType(TextField)),
        'axi_bad',
      );
      await tester.tap(_dialogButton('Check invite'));
      await tester.pumpAndSettle();
      expect(
        find.text('This invite is not valid or has been revoked.'),
        findsOneWidget,
      );
      expect(bridge.calls.where((c) => c == 'inspectInvite:axi_bad').length, 1);

      await tester.enterText(
        find.descendant(of: _dialog(), matching: find.byType(TextField)),
        'axi_good',
      );
      await tester.tap(_dialogButton('Check invite'));
      await tester.pumpAndSettle();
      expect(
        find.descendant(of: _dialog(), matching: find.text('Beta team')),
        findsOneWidget,
      );
      expect(
        bridge.calls.where((c) => c == 'inspectInvite:axi_good').length,
        1,
      );

      await tester.tap(_dialogButton('Join team'));
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('redeemInvite:axi_good'));
      expect(_path(tester), '/teams/team-9');
    },
  );

  testWidgets('closing_invite_reveal_wipes_link_and_never_persists', (
    tester,
  ) async {
    const link = 'https://axongw.local:44415/invite#axi_secret';
    final bridge = _bridge()
      ..authConfigValue = const BridgeAuthConfig(
        mode: AuthMode.oidc,
        oidc: fakeOidcConfig,
        webUrl: 'https://axongw.local:44415/',
      )
      ..teamDetails[_teamId] = _detail()
      ..invitesValue[_teamId] = [];
    await pumpAxonApp(tester, bridge);
    await _openTeam(tester, _teamId);
    await tester.tap(find.widgetWithText(AxonButton, 'Invite member'));
    await tester.pumpAndSettle();
    expect(_dialog(), findsOneWidget);
    await tester.tap(_dialogButton('Create invite'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('createInvite:team-1:'));
    expect(find.text('Shown once'), findsOneWidget);
    expect(find.text(link), findsOneWidget);

    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.text(link), findsOneWidget);
    await tester.tapAt(const Offset(4, 4));
    await tester.pumpAndSettle();
    expect(find.text(link), findsOneWidget);

    await tester.tap(_dialogButton('Done'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 40));
    expect(find.byType(TextField), findsNothing);
    await tester.pumpAndSettle();
    expect(find.byType(AxonDialog), findsNothing);
    expect(find.textContaining('axi_secret'), findsNothing);
    expect(find.textContaining('/invite#'), findsNothing);
    final all = await SharedPreferencesAsync().getAll();
    expect(
      all.values.where((v) => v.toString().contains('axi_secret')),
      isEmpty,
    );

    await tester.pumpWidget(const SizedBox());
    await tester.pumpAndSettle();

    final fallback = _bridge()
      ..teamDetails[_teamId] = _detail()
      ..invitesValue[_teamId] = []
      ..createdInviteValue = const BridgeCreatedInvite(
        invite: BridgeInvite(
          id: 'invite-2',
          teamId: _teamId,
          createdBy: 'self-1',
          expiresAt: '2026-02-01T00:00:00Z',
          createdAt: '2026-01-01T00:00:00Z',
        ),
        code: 'axi_plain',
      );
    await pumpAxonApp(tester, fallback);
    await _openTeam(tester, _teamId);
    await tester.tap(find.widgetWithText(AxonButton, 'Invite member'));
    await tester.pumpAndSettle();
    await tester.tap(_dialogButton('Create invite'));
    await tester.pumpAndSettle();
    expect(find.text('axi_plain'), findsOneWidget);
    expect(find.textContaining('/invite#'), findsNothing);
    await tester.tap(_dialogButton('Done'));
    await tester.pumpAndSettle();
    expect(find.textContaining('axi_plain'), findsNothing);
  });

  testWidgets('team_detail_revokes_invite_and_deletes_team_with_typed_name', (
    tester,
  ) async {
    final bridge = _bridge()
      ..teamDetails[_teamId] = _detail()
      ..invitesValue[_teamId] = const [
        BridgeInvite(
          id: 'inv-1',
          teamId: _teamId,
          email: 'new@axongw.dev',
          createdBy: 'self-1',
          expiresAt: '2099-01-01T00:00:00Z',
          createdAt: '2026-01-01T00:00:00Z',
        ),
        BridgeInvite(
          id: 'inv-2',
          teamId: _teamId,
          createdBy: 'self-1',
          expiresAt: '2099-01-01T00:00:00Z',
          createdAt: '2026-01-01T00:00:00Z',
        ),
      ];
    await pumpAxonApp(tester, bridge);
    await _openTeam(tester, _teamId);
    expect(find.text('new@axongw.dev'), findsOneWidget);
    expect(find.text('Anyone with the link'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('revoke-invite-inv-1')));
    await tester.pumpAndSettle();
    expect(
      find.text(
        'Revoke the invite for new@axongw.dev? The link stops working at once.',
      ),
      findsOneWidget,
    );
    await tester.tap(_dialogButton('Revoke'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('revokeInvite:team-1:inv-1'));
    expect(find.text('new@axongw.dev'), findsNothing);
    expect(find.text('Anyone with the link'), findsOneWidget);

    await tester.tap(find.widgetWithText(AxonButton, 'Delete team'));
    await tester.pumpAndSettle();
    expect(
      find.text(
        'Delete Core team and everything it owns? Type the team name to confirm.',
      ),
      findsOneWidget,
    );
    await tester.enterText(
      find.descendant(of: _dialog(), matching: find.byType(TextField)),
      'core',
    );
    await tester.pump();
    await tester.tap(_dialogButton('Delete team'));
    await tester.pump();
    expect(bridge.calls.where((c) => c.startsWith('deleteTeam')), isEmpty);
    await tester.enterText(
      find.descendant(of: _dialog(), matching: find.byType(TextField)),
      'Core team',
    );
    await tester.pump();
    final meBefore = _count(bridge, 'me');
    await tester.tap(_dialogButton('Delete team'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('deleteTeam:team-1:Core team'));
    expect(_path(tester), '/teams');
    expect(_count(bridge, 'me'), greaterThan(meBefore));
    await tester.pumpAndSettle();
    expect(_count(bridge, 'team:$_teamId'), 1);
  });

  testWidgets('team_detail_owner_renames_and_manages_members', (tester) async {
    final bridge = _bridge()
      ..teamDetails[_teamId] = _detail(
        members: [
          _member('self-1', name: 'Alice Admin', role: TeamRole.owner),
          _member(
            'pending-1',
            name: 'Pending User',
            status: UserStatus.pending,
          ),
          _member('active-1', name: 'Active User'),
          _member('owner-2', name: 'Other Owner', role: TeamRole.owner),
          _member('remove-1', name: 'Remove Me'),
        ],
      );
    await pumpAxonApp(tester, bridge);
    await _openTeam(tester, _teamId);

    final pendingButton = find.byKey(const ValueKey('make-owner-pending-1'));
    expect(pendingButton, findsOneWidget);
    await tester.tap(pendingButton);
    await tester.pump();
    expect(
      bridge.calls.where((c) => c.startsWith('setMemberRole:team-1:pending-1')),
      isEmpty,
    );

    final meBeforePromote = _count(bridge, 'me');
    await tester.tap(find.byKey(const ValueKey('make-owner-active-1')));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('setMemberRole:team-1:active-1:owner'));
    expect(_count(bridge, 'me'), greaterThan(meBeforePromote));

    await tester.tap(find.byKey(const ValueKey('make-member-owner-2')));
    await tester.pumpAndSettle();
    expect(
      find.text('Make Other Owner a member of Core team?'),
      findsOneWidget,
    );
    await tester.tap(_dialogButton('Make member'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('setMemberRole:team-1:owner-2:member'));

    await tester.tap(find.byKey(const ValueKey('remove-member-remove-1')));
    await tester.pumpAndSettle();
    expect(find.text('Remove Remove Me from Core team?'), findsOneWidget);
    await tester.tap(_dialogButton('Remove'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('removeMember:team-1:remove-1'));
    expect(find.text('Remove Me'), findsNothing);

    final meBeforeRename = _count(bridge, 'me');
    await tester.tap(find.widgetWithText(AxonButton, 'Rename'));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.descendant(of: _dialog(), matching: find.byType(TextField)),
      'Core Prime',
    );
    await tester.tap(_dialogButton('Save'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('renameTeam:team-1:Core Prime'));
    expect(_count(bridge, 'me'), greaterThan(meBeforeRename));
    expect(find.text('Core Prime'), findsWidgets);

    bridge.setMemberRoleError = const ApiError(
      kind: ApiErrorKind.problem,
      code: ErrorCode.lastTeamOwner,
      title: 'Last team owner',
      status: 409,
    );
    await tester.tap(find.byKey(const ValueKey('make-member-self-1')));
    await tester.pumpAndSettle();
    await tester.tap(_dialogButton('Make member'));
    await tester.pumpAndSettle();
    expect(find.text('A team needs at least one owner.'), findsOneWidget);
    await tester.tap(_dialogButton('Cancel'));
    await tester.pumpAndSettle();
    expect(_dialog(), findsNothing);

    bridge.removeMemberError = const ApiError(
      kind: ApiErrorKind.problem,
      code: ErrorCode.lastTeamOwner,
      title: 'Last team owner',
      status: 409,
    );
    await tester.tap(find.widgetWithText(AxonButton, 'Leave team'));
    await tester.pumpAndSettle();
    await tester.tap(_dialogButton('Leave team'));
    await tester.pumpAndSettle();
    expect(find.text('A team needs at least one owner.'), findsOneWidget);
    expect(_path(tester), '/teams/team-1');
  });

  testWidgets(
    'teams_screens_meet_accessibility_guidelines_at_360px_and_1280px',
    (tester) async {
      final handle = tester.ensureSemantics();
      for (final size in [const Size(360, 800), const Size(1280, 800)]) {
        final bridge = _bridge()
          ..teamsValue = [
            BridgeTeamMembership(
              team: _team(_teamId, 'Core team'),
              role: TeamRole.owner,
            ),
          ]
          ..teamDetails[_teamId] = _detail(
            members: [
              _member('self-1', name: 'Alice Admin', role: TeamRole.owner),
              _member(
                'pending-1',
                name: 'Pending User',
                status: UserStatus.pending,
              ),
              _member('active-1', name: 'Active User', role: TeamRole.owner),
            ],
          )
          ..invitesValue[_teamId] = const [
            BridgeInvite(
              id: 'inv-1',
              teamId: _teamId,
              email: 'new@axongw.dev',
              createdBy: 'self-1',
              expiresAt: '2099-01-01T00:00:00Z',
              createdAt: '2026-01-01T00:00:00Z',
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
        final container = ProviderScope.containerOf(
          tester.element(find.byType(AxonApp)),
        );
        for (final path in ['/teams', '/teams/$_teamId']) {
          _router(tester).go(path);
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          for (final mode in [ThemeMode.light, ThemeMode.dark]) {
            await container
                .read(themeControllerProvider.notifier)
                .setMode(mode);
            await tester.pumpAndSettle();
            expect(tester.takeException(), isNull);
            await expectLater(tester, meetsGuideline(textContrastGuideline));
            await expectLater(
              tester,
              meetsGuideline(labeledTapTargetGuideline),
            );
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
    },
  );

  testWidgets('in_flight_invite_create_ignores_escape_and_barrier', (
    tester,
  ) async {
    final bridge = _bridge()
      ..teamDetails[_teamId] = _detail()
      ..invitesValue[_teamId] = []
      ..createInviteGate = Completer<void>();
    await pumpAxonApp(tester, bridge);
    await _openTeam(tester, _teamId);
    await tester.tap(find.widgetWithText(AxonButton, 'Invite member'));
    await tester.pumpAndSettle();
    await tester.tap(_dialogButton('Create invite'));
    await tester.pump();
    expect(
      find.descendant(of: _dialog(), matching: find.text('Creating…')),
      findsOneWidget,
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.byType(AxonDialog), findsOneWidget);
    await tester.tapAt(const Offset(4, 4));
    await tester.pumpAndSettle();
    expect(find.byType(AxonDialog), findsOneWidget);
    bridge.createInviteGate!.complete();
    await tester.pumpAndSettle();
    expect(find.text('Shown once'), findsOneWidget);
    expect(find.textContaining('axi_secret'), findsOneWidget);
  });

  testWidgets('auth_transition_error_in_confirm_does_not_run_success_path', (
    tester,
  ) async {
    final bridge = _bridge()
      ..teamDetails[_teamId] = _detail()
      ..setMemberRoleError = const ApiError(
        kind: ApiErrorKind.problem,
        code: ErrorCode.accountDisabled,
        title: 'Account disabled',
        status: 403,
      );
    await pumpAxonApp(tester, bridge);
    await _openTeam(tester, _teamId);
    await tester.tap(find.byKey(const ValueKey('make-member-owner-2')));
    await tester.pumpAndSettle();
    await tester.tap(_dialogButton('Make member'));
    await tester.pumpAndSettle();
    expect(find.byType(DisabledScreen), findsOneWidget);
    expect(_path(tester), '/disabled');
  });

  testWidgets('team_detail_keeps_content_and_scroll_while_refetching', (
    tester,
  ) async {
    final bridge = _bridge()
      ..teamDetails[_teamId] = _detail(
        members: [
          _member('self-1', name: 'Alice Admin', role: TeamRole.owner),
          for (var i = 0; i < 30; i++) _member('m$i', name: 'Member $i'),
        ],
      )
      ..invitesValue[_teamId] = [];
    await pumpAxonApp(tester, bridge);
    await _openTeam(tester, _teamId);
    final makeOwner = find.byKey(const ValueKey('make-owner-m25'));
    await tester.ensureVisible(makeOwner);
    await tester.pumpAndSettle();
    final position = tester
        .state<ScrollableState>(
          find
              .ancestor(
                of: find.byType(TeamDetailScreen),
                matching: find.byType(Scrollable),
              )
              .first,
        )
        .position;
    final offset = position.pixels;
    expect(offset, greaterThan(0));

    final gate = bridge.teamGate = Completer<void>();
    await tester.tap(makeOwner);
    await tester.pumpAndSettle();
    expect(_count(bridge, 'team:$_teamId'), 2);
    expect(find.text('Member 25'), findsOneWidget);

    gate.complete();
    await tester.pumpAndSettle();
    expect(position.pixels, offset);
    expect(find.byKey(const ValueKey('make-member-m25')), findsOneWidget);
  });

  testWidgets('self_demotion_does_not_load_the_owner_only_invites', (
    tester,
  ) async {
    final bridge = _bridge()
      ..teamDetails[_teamId] = _detail()
      ..invitesValue[_teamId] = [];
    await pumpAxonApp(tester, bridge);
    await _openTeam(tester, _teamId);
    expect(_count(bridge, 'invites:$_teamId'), 1);
    final demote = find.byKey(const ValueKey('make-member-self-1'));
    await tester.ensureVisible(demote);
    await tester.pumpAndSettle();
    await tester.tap(demote);
    await tester.pumpAndSettle();
    await tester.tap(_dialogButton('Make member'));
    await tester.pumpAndSettle();
    expect(find.text('Rename'), findsNothing);
    expect(_count(bridge, 'invites:$_teamId'), 1);
  });
}
