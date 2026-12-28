import 'dart:async';
import 'dart:math' as math;

import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/main.dart';
import 'package:axon/ui/screens/disabled_screen.dart';
import 'package:axon/ui/screens/users_screen.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:axon/ui/widgets/axon_button.dart';
import 'package:axon/ui/widgets/axon_dialog.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import 'fakes/fake_axon_bridge.dart';
import 'support.dart';

BridgeUser _user(
  String id, {
  String? name,
  String? email,
  UserRole role = UserRole.member,
  UserStatus status = UserStatus.active,
  String? lastSeenAt,
}) => BridgeUser(
  id: id,
  displayName: name ?? id,
  email: email ?? '$id@axongw.dev',
  emailVerified: true,
  role: role,
  status: status,
  lastSeenAt: lastSeenAt,
  createdAt: '2026-01-01T00:00:00Z',
);

BridgeTeam _team(String id, String name) =>
    BridgeTeam(id: id, name: name, createdAt: '2026-01-01T00:00:00Z');

BridgeOwnerlessTeamMember _ownerlessMember(
  String id, {
  String? name,
  TeamRole role = TeamRole.member,
}) => BridgeOwnerlessTeamMember(
  userId: id,
  displayName: name ?? id,
  email: '$id@axongw.dev',
  role: role,
);

BridgeOwnerlessTeam _ownerlessTeam(
  String id,
  String name, {
  required bool canDelete,
  required List<BridgeOwnerlessTeamMember> members,
}) => BridgeOwnerlessTeam(
  team: _team(id, name),
  members: members,
  canDelete: canDelete,
);

FakeAxonBridge _adminBridge() => FakeAxonBridge()
  ..signedIn = true
  ..meValue = fakeMe(
    id: 'self-1',
    displayName: 'Alice Admin',
    role: UserRole.admin,
  );

GoRouter _router(WidgetTester tester) =>
    GoRouter.of(tester.element(find.byType(Overlay).first));

String _path(WidgetTester tester) =>
    _router(tester).routerDelegate.currentConfiguration.uri.path;

Future<void> _openUsers(WidgetTester tester) async {
  _router(tester).go('/admin/users');
  await tester.pumpAndSettle();
}

Finder _topDialog() => find.byType(AxonDialog).last;

Finder _dialogButton(String label) => find.descendant(
  of: _topDialog(),
  matching: find.widgetWithText(AxonButton, label),
);

int _count(FakeAxonBridge bridge, String call) =>
    bridge.calls.where((c) => c == call).length;

Future<void> _tap(WidgetTester tester, Finder finder) async {
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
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

BridgeUserPage _pagedUsers(
  List<BridgeUser> all, {
  String? search,
  UserStatus? status,
  int? page,
  int? pageSize,
}) {
  if (pageSize == 1) {
    return BridgeUserPage(
      items: const [],
      total: BigInt.zero,
      page: BigInt.one,
      pageSize: BigInt.one,
    );
  }
  final filtered = all
      .where(
        (u) =>
            (search == null ||
                search.isEmpty ||
                u.displayName.toLowerCase().contains(search.toLowerCase())) &&
            (status == null || u.status == status),
      )
      .toList();
  final p = page ?? 1;
  final size = pageSize ?? 20;
  final start = (p - 1) * size;
  final slice = start >= filtered.length
      ? <BridgeUser>[]
      : filtered.sublist(start, math.min(start + size, filtered.length));
  return BridgeUserPage(
    items: slice,
    total: BigInt.from(filtered.length),
    page: BigInt.from(p),
    pageSize: BigInt.from(size),
  );
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(useMemoryPreferences);

  testWidgets('admin_users_lists_searches_filters_and_paginates', (
    tester,
  ) async {
    final all = List.generate(
      45,
      (i) => _user('u$i', name: i == 0 ? 'Bob Zero' : 'User $i'),
    );
    final bridge = _adminBridge()
      ..usersHandler = ({search, status, page, pageSize}) async =>
          _pagedUsers(
            all,
            search: search,
            status: status,
            page: page,
            pageSize: pageSize,
          );
    await pumpAxonApp(tester, bridge);
    await _openUsers(tester);
    expect(find.byType(UsersScreen), findsOneWidget);
    expect(find.text('User 1'), findsOneWidget);
    expect(find.text('1–20 of 45'), findsOneWidget);
    expect(bridge.calls, contains('users:::1:20'));

    await _tap(tester, find.text('Next'));
    expect(bridge.calls, contains('users:::2:20'));
    expect(find.text('21–40 of 45'), findsOneWidget);
    expect(find.text('User 20'), findsOneWidget);
    await _tap(tester, find.text('Previous'));
    expect(find.text('1–20 of 45'), findsOneWidget);

    await tester.ensureVisible(find.byType(TextField));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), 'Bob');
    await tester.pump();
    expect(bridge.calls.where((c) => c.startsWith('users:Bob')), isEmpty);
    await tester.pump(const Duration(milliseconds: 100));
    expect(bridge.calls.where((c) => c.startsWith('users:Bob')), isEmpty);
    await tester.pump(const Duration(milliseconds: 150));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('users:Bob::1:20'));
    expect(find.text('Bob Zero'), findsOneWidget);
    expect(find.text('User 1'), findsNothing);
  });

  testWidgets('changing_filter_resets_pagination_to_page_one', (
    tester,
  ) async {
    final all = List.generate(45, (i) => _user('u$i', name: 'User $i'));
    final bridge = _adminBridge()
      ..usersHandler = ({search, status, page, pageSize}) async =>
          _pagedUsers(
            all,
            search: search,
            status: status,
            page: page,
            pageSize: pageSize,
          );
    await pumpAxonApp(tester, bridge);
    await _openUsers(tester);
    await _tap(tester, find.text('Next'));
    expect(bridge.calls, contains('users:::2:20'));
    expect(find.text('21–40 of 45'), findsOneWidget);

    await tester.tap(find.widgetWithText(AxonButton, 'Pending'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('users::pending:1:20'));
    expect(find.text('21–40 of 45'), findsNothing);
    expect(find.text('No users match these filters.'), findsOneWidget);
  });

  testWidgets(
    'approving_user_updates_pending_badge_and_disabling_refreshes_ownerless_teams',
    (tester) async {
      final handle = tester.ensureSemantics();
      final users = <BridgeUser>[
        _user('u-pending', name: 'Pending One', status: UserStatus.pending),
        _user('u-sole', name: 'Sole Owner'),
      ];
      var ownerless = <BridgeOwnerlessTeam>[];
      final bridge = _adminBridge();
      bridge.usersHandler = ({search, status, page, pageSize}) async {
        if (pageSize == 1) {
          final count = users
              .where((u) => u.status == UserStatus.pending)
              .length;
          return BridgeUserPage(
            items: const [],
            total: BigInt.from(count),
            page: BigInt.one,
            pageSize: BigInt.one,
          );
        }
        final list = users
            .where((u) => status == null || u.status == status)
            .toList();
        return BridgeUserPage(
          items: list,
          total: BigInt.from(list.length),
          page: BigInt.one,
          pageSize: BigInt.from(20),
        );
      };
      bridge.userDetails['u-sole'] = BridgeUserDetail(
        user: users[1],
        teams: const [],
      );
      bridge.updateUserHandler = (id, {role, status}) async {
        final index = users.indexWhere((u) => u.id == id);
        final current = users[index];
        final updated = _user(
          current.id,
          name: current.displayName,
          email: current.email,
          role: role ?? current.role,
          status: status ?? current.status,
        );
        users[index] = updated;
        final detail = bridge.userDetails[id];
        if (detail != null) {
          bridge.userDetails[id] = BridgeUserDetail(
            user: updated,
            teams: detail.teams,
          );
        }
        if (status == UserStatus.disabled && id == 'u-sole') {
          ownerless = [
            _ownerlessTeam(
              'ot-new',
              'Orphan team',
              canDelete: true,
              members: [
                _ownerlessMember(
                  'u-sole',
                  name: 'Sole Owner',
                  role: TeamRole.owner,
                ),
                _ownerlessMember('m1', name: 'Member One'),
              ],
            ),
          ];
        }
        return updated;
      };
      bridge.ownerlessTeamsHandler = ({page, pageSize}) async =>
          BridgeOwnerlessTeamPage(
            items: ownerless,
            total: BigInt.from(ownerless.length),
            page: BigInt.one,
            pageSize: BigInt.from(20),
          );
      await pumpAxonApp(tester, bridge);
      await _openUsers(tester);
      expect(semanticsLabels(tester), contains('Users, 1 pending'));

      await tester.tap(find.byKey(const ValueKey('approve-user-u-pending')));
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('updateUser:u-pending::active'));
      expect(semanticsLabels(tester), contains('Users'));
      expect(semanticsLabels(tester), isNot(contains('Users, 1 pending')));

      await tester.tap(find.byKey(const ValueKey('details-user-u-sole')));
      await tester.pumpAndSettle();
      expect(_topDialog(), findsOneWidget);
      await tester.tap(
        find.descendant(
          of: _topDialog(),
          matching: find.widgetWithText(AxonButton, 'Disable user'),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(_dialogButton('Disable user'));
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('updateUser:u-sole::disabled'));
      expect(
        bridge.calls.where((c) => c.startsWith('ownerlessTeams:' )).length,
        greaterThanOrEqualTo(2),
      );
      expect(find.text('Orphan team'), findsOneWidget);
      handle.dispose();
    },
  );

  testWidgets('user_detail_resolves_inviter_handles_404_tombstone_and_hides_audit_link', (
    tester,
  ) async {
    final target = _user('target-1', name: 'Target User', status: UserStatus.pending);
    final bridge = _adminBridge()
      ..usersHandler = ({search, status, page, pageSize}) async {
        if (pageSize == 1) {
          return BridgeUserPage(
            items: const [],
            total: BigInt.zero,
            page: BigInt.one,
            pageSize: BigInt.one,
          );
        }
        return BridgeUserPage(
          items: [target],
          total: BigInt.one,
          page: BigInt.one,
          pageSize: BigInt.from(20),
        );
      };
    bridge.userDetails['target-1'] = BridgeUserDetail(
      user: target,
      teams: [
        BridgeTeamMembership(
          team: _team('t1', 'Team One'),
          role: TeamRole.member,
          invitedBy: 'inv-known',
        ),
        BridgeTeamMembership(
          team: _team('t2', 'Team Two'),
          role: TeamRole.member,
          invitedBy: 'inv-missing',
        ),
        BridgeTeamMembership(
          team: _team('t3', 'Team Three'),
          role: TeamRole.member,
          invitedBy: 'inv-broken',
        ),
      ],
    );
    bridge.userDetails['inv-known'] = BridgeUserDetail(
      user: _user('inv-known', name: 'Inviter Known'),
      teams: const [],
    );
    bridge.userErrors['inv-missing'] = const ApiError(
      kind: ApiErrorKind.problem,
      code: ErrorCode.notFound,
      title: 'Not found',
      status: 404,
    );
    bridge.userErrors['inv-broken'] = const ApiError(
      kind: ApiErrorKind.problem,
      code: ErrorCode.serviceUnavailable,
      title: 'Service unavailable',
      status: 500,
    );
    await pumpAxonApp(tester, bridge);
    await _openUsers(tester);
    await tester.tap(find.byKey(const ValueKey('details-user-target-1')));
    await tester.pumpAndSettle();
    expect(_topDialog(), findsOneWidget);
    expect(find.text('Inviter Known'), findsOneWidget);
    expect(find.text('Unknown or removed user'), findsOneWidget);
    expect(find.text('Name could not be loaded'), findsOneWidget);
    expect(find.text('View audit log'), findsNothing);
    expect(find.text('target-1'), findsOneWidget);
  });

  testWidgets('sole_team_owner_delete_names_teams_and_explains_recovery_path', (
    tester,
  ) async {
    final target = _user('target-1', name: 'Target User');
    final bridge = _adminBridge()
      ..usersHandler = ({search, status, page, pageSize}) async {
        if (pageSize == 1) {
          return BridgeUserPage(
            items: const [],
            total: BigInt.zero,
            page: BigInt.one,
            pageSize: BigInt.one,
          );
        }
        return BridgeUserPage(
          items: [target],
          total: BigInt.one,
          page: BigInt.one,
          pageSize: BigInt.from(20),
        );
      }
      ..deleteUserError = const ApiError(
        kind: ApiErrorKind.problem,
        code: ErrorCode.soleTeamOwner,
        title: 'Sole team owner',
        status: 409,
        teams: ['t1', 'raw-uuid'],
      );
    bridge.userDetails['target-1'] = BridgeUserDetail(
      user: target,
      teams: [
        BridgeTeamMembership(
          team: _team('t1', 'Blocking Team'),
          role: TeamRole.member,
        ),
      ],
    );
    await pumpAxonApp(tester, bridge);
    await _openUsers(tester);
    await tester.tap(find.byKey(const ValueKey('details-user-target-1')));
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(
        of: _topDialog(),
        matching: find.widgetWithText(AxonButton, 'Delete user'),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(_dialogButton('Delete user'));
    await tester.pumpAndSettle();
    expect(
      find.descendant(
        of: _topDialog(),
        matching: find.text(
          'Disable the user, settle these teams in Teams without an active '
          'owner on this page, then delete the user.',
        ),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: _topDialog(),
        matching: find.text('Blocking Team'),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(of: _topDialog(), matching: find.text('raw-uuid')),
      findsOneWidget,
    );
  });

  testWidgets('admin_demoting_self_refreshes_me_and_leaves_admin_users', (
    tester,
  ) async {
    final self = _user(
      'self-1',
      name: 'Alice Admin',
      role: UserRole.admin,
    );
    final bridge = _adminBridge()
      ..usersHandler = ({search, status, page, pageSize}) async {
        if (pageSize == 1) {
          return BridgeUserPage(
            items: const [],
            total: BigInt.zero,
            page: BigInt.one,
            pageSize: BigInt.one,
          );
        }
        return BridgeUserPage(
          items: [self],
          total: BigInt.one,
          page: BigInt.one,
          pageSize: BigInt.from(20),
        );
      };
    bridge.userDetails['self-1'] = BridgeUserDetail(
      user: self,
      teams: const [],
    );
    bridge.updateUserHandler = (id, {role, status}) async {
      final updated = _user(
        'self-1',
        name: 'Alice Admin',
        role: role ?? UserRole.admin,
      );
      bridge.meValue = fakeMe(
        id: 'self-1',
        displayName: 'Alice Admin',
        role: updated.role,
        status: updated.status,
      );
      return updated;
    };
    await pumpAxonApp(tester, bridge);
    await _openUsers(tester);
    final meBefore = _count(bridge, 'me');
    await tester.tap(find.byKey(const ValueKey('details-user-self-1')));
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(
        of: _topDialog(),
        matching: find.widgetWithText(AxonButton, 'Make member'),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(_dialogButton('Make member'));
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('updateUser:self-1:member:'));
    expect(_count(bridge, 'me'), greaterThan(meBefore));
    expect(_path(tester), '/');
    expect(find.byType(AxonDialog), findsNothing);
  });

  testWidgets('admin_disabling_self_lands_on_disabled_screen', (tester) async {
    final self = _user(
      'self-1',
      name: 'Alice Admin',
      role: UserRole.admin,
    );
    final bridge = _adminBridge()
      ..usersHandler = ({search, status, page, pageSize}) async {
        if (pageSize == 1) {
          return BridgeUserPage(
            items: const [],
            total: BigInt.zero,
            page: BigInt.one,
            pageSize: BigInt.one,
          );
        }
        return BridgeUserPage(
          items: [self],
          total: BigInt.one,
          page: BigInt.one,
          pageSize: BigInt.from(20),
        );
      };
    bridge.userDetails['self-1'] = BridgeUserDetail(
      user: self,
      teams: const [],
    );
    bridge.updateUserHandler = (id, {role, status}) async {
      bridge.meError = const ApiError(
        kind: ApiErrorKind.problem,
        code: ErrorCode.accountDisabled,
        title: 'Account disabled',
        status: 403,
      );
      return _user(
        'self-1',
        name: 'Alice Admin',
        role: UserRole.admin,
        status: UserStatus.disabled,
      );
    };
    await pumpAxonApp(tester, bridge);
    await _openUsers(tester);
    await tester.tap(find.byKey(const ValueKey('details-user-self-1')));
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(
        of: _topDialog(),
        matching: find.widgetWithText(AxonButton, 'Disable user'),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(_dialogButton('Disable user'));
    await tester.pumpAndSettle();
    expect(find.byType(DisabledScreen), findsOneWidget);
    expect(_path(tester), '/disabled');
    expect(find.byType(AxonDialog), findsNothing);
  });

  testWidgets(
    'ownerless_teams_handles_can_delete_true_false_no_owner_badge_and_actions',
    (tester) async {
      final bridge = _adminBridge()
        ..usersHandler = ({search, status, page, pageSize}) async {
          if (pageSize == 1) {
            return BridgeUserPage(
              items: const [],
              total: BigInt.zero,
              page: BigInt.one,
              pageSize: BigInt.one,
            );
          }
          return BridgeUserPage(
            items: const [],
            total: BigInt.zero,
            page: BigInt.one,
            pageSize: BigInt.from(20),
          );
        };
      final teams = [
        _ownerlessTeam(
          'ot-1',
          'First team',
          canDelete: true,
          members: [
            _ownerlessMember('o1', name: 'Owner One', role: TeamRole.owner),
            _ownerlessMember('m1', name: 'Member One'),
          ],
        ),
        _ownerlessTeam(
          'ot-2',
          'Second team',
          canDelete: false,
          members: [_ownerlessMember('m2', name: 'Member Two')],
        ),
      ];
      bridge.ownerlessTeamsHandler = ({page, pageSize}) async =>
          BridgeOwnerlessTeamPage(
            items: teams,
            total: BigInt.from(2),
            page: BigInt.one,
            pageSize: BigInt.from(20),
          );
      await pumpAxonApp(tester, bridge);
      await _openUsers(tester);
      expect(find.text('First team'), findsOneWidget);
      expect(find.text('Second team'), findsOneWidget);
      expect(find.text('ot-1'), findsOneWidget);
      expect(find.text('ot-2'), findsOneWidget);
      expect(find.text('No owner'), findsOneWidget);
      expect(find.text('▲'), findsOneWidget);
      expect(
        find.text(
          'The local user of api_key mode owns this team, so only an owner '
          'made here can delete it.',
        ),
        findsOneWidget,
      );
      expect(
        find.byKey(const ValueKey('ownerless-delete-ot-2')),
        findsNothing,
      );
      expect(find.widgetWithText(AxonButton, 'Delete team'), findsOneWidget);

      final meBefore = _count(bridge, 'me');
      await tester.tap(
        find.byKey(const ValueKey('ownerless-make-owner-ot-1-m1')),
      );
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('makeTeamOwner:ot-1:m1'));
      expect(_count(bridge, 'me'), greaterThan(meBefore));

      await tester.tap(
        find.byKey(const ValueKey('ownerless-remove-owner-ot-1-o1')),
      );
      await tester.pumpAndSettle();
      expect(
        find.text('Remove Owner One as an owner of First team?'),
        findsOneWidget,
      );
      await tester.tap(_dialogButton('Remove as owner'));
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('removeTeamOwner:ot-1:o1'));

      await tester.tap(find.byKey(const ValueKey('ownerless-delete-ot-1')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.descendant(of: _topDialog(), matching: find.byType(TextField)),
        'First team',
      );
      await tester.pump();
      await tester.tap(_dialogButton('Delete team'));
      await tester.pumpAndSettle();
      expect(bridge.calls, contains('deleteOwnerlessTeam:ot-1:First team'));
    },
  );

  testWidgets(
    'admin_users_meets_accessibility_guidelines_at_360px_and_1280px',
    (tester) async {
      final handle = tester.ensureSemantics();
      for (final size in [const Size(360, 800), const Size(1280, 800)]) {
        final teams = [
          _ownerlessTeam(
            'ot-1',
            'First team',
            canDelete: true,
            members: [
              _ownerlessMember('o1', name: 'Owner One', role: TeamRole.owner),
              _ownerlessMember('m1', name: 'Member One'),
            ],
          ),
          _ownerlessTeam(
            'ot-2',
            'Second team',
            canDelete: false,
            members: [_ownerlessMember('m2', name: 'Member Two')],
          ),
        ];
        final users = [
          _user('u1', name: 'Pending User', status: UserStatus.pending),
          _user('u2', name: 'Active User'),
          _user('u3', name: 'Disabled User', status: UserStatus.disabled),
        ];
        final bridge = _adminBridge()
          ..ownerlessTeamsHandler = ({page, pageSize}) async =>
              BridgeOwnerlessTeamPage(
                items: teams,
                total: BigInt.from(2),
                page: BigInt.one,
                pageSize: BigInt.from(20),
              );
        bridge.usersHandler = ({search, status, page, pageSize}) async {
          if (pageSize == 1) {
            final count = users
                .where((u) => u.status == UserStatus.pending)
                .length;
            return BridgeUserPage(
              items: const [],
              total: BigInt.from(count),
              page: BigInt.one,
              pageSize: BigInt.one,
            );
          }
          return _pagedUsers(
            users,
            search: search,
            status: status,
            page: page,
            pageSize: pageSize,
          );
        };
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
        await _openUsers(tester);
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

  testWidgets('user_detail_disables_other_actions_while_action_is_in_flight', (
    tester,
  ) async {
    final target = _user(
      'target-1',
      name: 'Target User',
      status: UserStatus.pending,
    );
    final gate = Completer<void>();
    final bridge = _adminBridge()
      ..usersHandler = ({search, status, page, pageSize}) async {
        if (pageSize == 1) {
          return BridgeUserPage(
            items: const [],
            total: BigInt.one,
            page: BigInt.one,
            pageSize: BigInt.one,
          );
        }
        return BridgeUserPage(
          items: [target],
          total: BigInt.one,
          page: BigInt.one,
          pageSize: BigInt.from(20),
        );
      }
      ..updateUserGate = gate;
    bridge.userDetails['target-1'] = BridgeUserDetail(
      user: target,
      teams: const [],
    );
    bridge.updateUserHandler = (id, {role, status}) async {
      final updated = _user(
        'target-1',
        name: 'Target User',
        role: role ?? UserRole.member,
        status: status ?? UserStatus.pending,
      );
      bridge.userDetails['target-1'] = BridgeUserDetail(
        user: updated,
        teams: const [],
      );
      return updated;
    };
    await pumpAxonApp(tester, bridge);
    await _openUsers(tester);
    await tester.tap(find.byKey(const ValueKey('details-user-target-1')));
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(
        of: _topDialog(),
        matching: find.widgetWithText(AxonButton, 'Approve'),
      ),
    );
    await tester.pump();
    expect(
      find.descendant(
        of: _topDialog(),
        matching: find.text('Approving…'),
      ),
      findsOneWidget,
    );
    await tester.tap(
      find.descendant(
        of: _topDialog(),
        matching: find.widgetWithText(AxonButton, 'Disable user'),
      ),
      warnIfMissed: false,
    );
    await tester.pump();
    expect(find.byType(AxonDialog), findsOneWidget);
    await tester.tap(
      find.descendant(
        of: _topDialog(),
        matching: find.widgetWithText(AxonButton, 'Delete user'),
      ),
      warnIfMissed: false,
    );
    await tester.pump();
    expect(find.byType(AxonDialog), findsOneWidget);
    gate.complete();
    await tester.pumpAndSettle();
    expect(bridge.calls, contains('updateUser:target-1::active'));
  });
}
