import 'dart:io';
import 'dart:ui' show ImageByteFormat;

import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/main.dart';
import 'package:axon/providers/session_fetch.dart';
import 'package:axon/router/app_router.dart';
import 'package:axon/services/axon_bridge.dart';
import 'package:axon/services/preferences.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fakes/fake_axon_bridge.dart';
import 'support.dart';

Future<void> _loadFonts() async {
  Future<void> load(String family, List<String> assets) async {
    final loader = FontLoader(family);
    for (final asset in assets) {
      loader.addFont(rootBundle.load(asset));
    }
    await loader.load();
  }

  await load('Bricolage Grotesque', [
    'assets/fonts/BricolageGrotesque-SemiBold.ttf',
    'assets/fonts/BricolageGrotesque-Bold.ttf',
  ]);
  await load('Onest', [
    'assets/fonts/Onest-Regular.ttf',
    'assets/fonts/Onest-Medium.ttf',
  ]);
  await load('JetBrains Mono', [
    'assets/fonts/JetBrainsMono-Regular.ttf',
    'assets/fonts/JetBrainsMono-Medium.ttf',
    'assets/fonts/JetBrainsMono-SemiBold.ttf',
  ]);
  await load('packages/lucide_icons_flutter/Lucide', [
    'packages/lucide_icons_flutter/assets/lucide.ttf',
  ]);
  Future<void> loadFile(String family, String path) async {
    final file = File(path);
    if (!file.existsSync()) return;
    final loader = FontLoader(family);
    loader.addFont(Future.value(ByteData.sublistView(file.readAsBytesSync())));
    await loader.load();
  }

  if (Platform.isWindows) {
    await loadFile('Segoe UI', 'C:/Windows/Fonts/segoeui.ttf');
    await loadFile('Segoe UI', 'C:/Windows/Fonts/seguisym.ttf');
  }
}

BridgeToken _syntheticToken({
  required String id,
  required String name,
  required String prefix,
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

BridgeTeam _syntheticTeam(String id, String name) =>
    BridgeTeam(id: id, name: name, createdAt: '2026-01-05T00:00:00Z');

BridgeUser _syntheticUser(
  String id,
  String name, {
  required String email,
  UserRole role = UserRole.member,
  UserStatus status = UserStatus.active,
  String? lastSeenAt,
}) => BridgeUser(
  id: id,
  displayName: name,
  email: email,
  emailVerified: true,
  role: role,
  status: status,
  lastSeenAt: lastSeenAt,
  createdAt: '2026-01-01T00:00:00Z',
);

Map<String, ({FakeAxonBridge bridge, String? route})> _scenarios() {
  const coreTeam = BridgeTeam(
    id: 'team-core',
    name: 'Core platform team',
    createdAt: '2026-01-05T00:00:00Z',
  );
  final adminUsers = <BridgeUser>[
    _syntheticUser(
      'self-1',
      'Alice Admin',
      email: 'alice.admin@axongw.dev',
      role: UserRole.admin,
      lastSeenAt: '2026-12-28T09:30:00Z',
    ),
    _syntheticUser(
      'u-pending',
      'Pending Person With A Long Display Name',
      email: 'pending.person.with.a.long.address@axongw.dev',
      status: UserStatus.pending,
    ),
    _syntheticUser(
      'u-active',
      'Active Analyst',
      email: 'active.analyst@axongw.dev',
      lastSeenAt: '2026-12-27T18:45:00Z',
    ),
    _syntheticUser(
      'u-disabled',
      'Disabled Account',
      email: 'disabled.account@axongw.dev',
      status: UserStatus.disabled,
    ),
    _syntheticUser(
      'u-member',
      'Dana Member',
      email: 'dana.member@axongw.dev',
      lastSeenAt: '2026-12-26T07:10:00Z',
    ),
  ];
  final ownerless = <BridgeOwnerlessTeam>[
    const BridgeOwnerlessTeam(
      team: coreTeam,
      members: [
        BridgeOwnerlessTeamMember(
          userId: 'u-owner',
          displayName: 'Bob Owner',
          email: 'bob.owner@axongw.dev',
          role: TeamRole.owner,
        ),
        BridgeOwnerlessTeamMember(
          userId: 'u-member',
          displayName: 'Dana Member',
          email: 'dana.member@axongw.dev',
          role: TeamRole.member,
        ),
      ],
      canDelete: true,
    ),
    const BridgeOwnerlessTeam(
      team: BridgeTeam(
        id: 'team-legacy',
        name: 'Legacy sandbox team',
        createdAt: '2026-01-06T00:00:00Z',
      ),
      members: [
        BridgeOwnerlessTeamMember(
          userId: 'u-active',
          displayName: 'Active Analyst',
          email: 'active.analyst@axongw.dev',
          role: TeamRole.member,
        ),
      ],
      canDelete: false,
    ),
  ];
  final adminBridge = FakeAxonBridge()
    ..signedIn = true
    ..meValue = fakeMe(
      id: 'self-1',
      displayName: 'Alice Admin',
      role: UserRole.admin,
    )
    ..ownerlessTeamsPage = BridgeOwnerlessTeamPage(
      items: ownerless,
      total: BigInt.from(ownerless.length),
      page: BigInt.one,
      pageSize: BigInt.from(20),
    );
  adminBridge.usersHandler = ({search, status, page, pageSize}) async {
    if (pageSize == 1) {
      final pending = adminUsers
          .where(
            (u) =>
                u.status == UserStatus.pending ||
                u.status == UserStatus.disabled,
          )
          .length;
      return BridgeUserPage(
        items: const [],
        total: BigInt.from(pending),
        page: BigInt.one,
        pageSize: BigInt.one,
      );
    }
    return BridgeUserPage(
      items: adminUsers,
      total: BigInt.from(adminUsers.length),
      page: BigInt.one,
      pageSize: BigInt.from(20),
    );
  };

  final teamDetailBridge = FakeAxonBridge()
    ..signedIn = true
    ..meValue = fakeMe(
      id: 'self-1',
      displayName: 'Alice Admin',
      role: UserRole.admin,
      teams: [fakeTeam('team-core', 'Core platform team')],
    );
  teamDetailBridge.teamDetails['team-core'] = BridgeTeamDetail(
    team: coreTeam,
    role: TeamRole.owner,
    members: const [
      BridgeTeamMember(
        userId: 'self-1',
        displayName: 'Alice Admin',
        email: 'alice.admin@axongw.dev',
        status: UserStatus.active,
        role: TeamRole.owner,
        joinedAt: '2026-01-05T00:00:00Z',
      ),
      BridgeTeamMember(
        userId: 'u-owner',
        displayName: 'Bob Owner',
        email: 'bob.owner@axongw.dev',
        status: UserStatus.active,
        role: TeamRole.owner,
        joinedAt: '2026-01-06T00:00:00Z',
      ),
      BridgeTeamMember(
        userId: 'u-member',
        displayName: 'Dana Member',
        email: 'dana.member@axongw.dev',
        status: UserStatus.active,
        role: TeamRole.member,
        joinedAt: '2026-01-08T00:00:00Z',
      ),
      BridgeTeamMember(
        userId: 'u-pending',
        displayName: 'Pending Person With A Long Display Name',
        email: 'pending.person.with.a.long.address@axongw.dev',
        status: UserStatus.pending,
        role: TeamRole.member,
        joinedAt: '2026-01-09T00:00:00Z',
      ),
      BridgeTeamMember(
        userId: 'u-disabled',
        displayName: 'Former Member',
        email: 'former.member@axongw.dev',
        status: UserStatus.disabled,
        role: TeamRole.member,
        joinedAt: '2026-01-10T00:00:00Z',
      ),
    ],
  );
  teamDetailBridge.invitesValue['team-core'] = const [
    BridgeInvite(
      id: 'inv-1',
      teamId: 'team-core',
      email: 'new.hire@axongw.dev',
      createdBy: 'self-1',
      expiresAt: '2027-01-15T12:00:00Z',
      createdAt: '2026-12-20T10:00:00Z',
    ),
    BridgeInvite(
      id: 'inv-2',
      teamId: 'team-core',
      createdBy: 'self-1',
      expiresAt: '2027-01-20T12:00:00Z',
      createdAt: '2026-12-21T10:00:00Z',
    ),
  ];

  final inviteBridge = FakeAxonBridge()
    ..signedIn = true
    ..meValue = fakeMe(
      id: 'self-1',
      displayName: 'Alice Admin',
      role: UserRole.admin,
    )
    ..invitePreviews['axi_preview'] = const BridgeInvitePreview(
      teamId: 'team-core',
      teamName: 'Core platform team',
      expiresAt: '2027-01-15T12:00:00Z',
    );

  final tokensBridge = FakeAxonBridge()
    ..signedIn = true
    ..meValue = fakeMe(
      id: 'self-1',
      displayName: 'Alice Admin',
      role: UserRole.member,
    )
    ..tokensValue = [
      _syntheticToken(
        id: 'tok-1',
        name: 'ci-runner',
        prefix: 'axk_1a2b3c4d',
        lastUsedAt: '2026-12-27T08:15:00Z',
      ),
      _syntheticToken(
        id: 'tok-2',
        name: 'legacy deployment pipeline token with a long name',
        prefix: 'axk_expired',
        expiresAt: '2026-01-15T12:00:00Z',
      ),
      _syntheticToken(
        id: 'tok-3',
        name: 'local-dev',
        prefix: 'axk_localdev',
        expiresAt: '2027-06-01T12:00:00Z',
        lastUsedAt: '2026-12-28T09:30:00Z',
      ),
      _syntheticToken(
        id: 'tok-4',
        name: 'team-runner',
        prefix: 'axk_team0000',
        teamId: 'team-core',
        teamName: 'Core platform team',
        lastUsedAt: '2026-12-28T10:15:00Z',
      ),
    ];

  final teamsBridge = FakeAxonBridge()
    ..signedIn = true
    ..meValue = fakeMe(
      id: 'self-1',
      displayName: 'Alice Admin',
      role: UserRole.member,
    )
    ..teamsValue = [
      BridgeTeamMembership(team: coreTeam, role: TeamRole.owner),
      BridgeTeamMembership(
        team: _syntheticTeam('team-edge', 'Edge inference team'),
        role: TeamRole.member,
      ),
      BridgeTeamMembership(
        team: _syntheticTeam(
          'team-research',
          'Research and evaluation sandbox with a long name',
        ),
        role: TeamRole.owner,
      ),
    ];

  return {
    'sign-in': (bridge: FakeAxonBridge(), route: null),
    'pending': (
      bridge: FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          role: UserRole.member,
          status: UserStatus.pending,
          teams: [fakeTeam('t1', 'Alpha team')],
        ),
      route: null,
    ),
    'disabled': (
      bridge: FakeAxonBridge()
        ..signedIn = true
        ..meError = const ApiError(
          kind: ApiErrorKind.problem,
          code: ErrorCode.accountDisabled,
          title: 'Account disabled',
          status: 403,
        ),
      route: null,
    ),
    'error': (
      bridge: FakeAxonBridge()
        ..signedIn = true
        ..meError = const ApiError(
          kind: ApiErrorKind.storage,
          title: 'storage',
        ),
      route: null,
    ),
    'home': (
      bridge: FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          displayName: 'Alice Admin',
          email: 'alice.admin@axongw.dev',
          role: UserRole.admin,
          teams: [
            fakeTeam('team-core', 'Core platform team'),
            fakeTeam('team-edge', 'Edge inference team'),
          ],
        )
        ..usersPage = BridgeUserPage(
          items: const [],
          total: BigInt.from(2),
          page: BigInt.one,
          pageSize: BigInt.one,
        ),
      route: '/',
    ),
    'profile': (
      bridge: FakeAxonBridge()
        ..signedIn = true
        ..meValue = fakeMe(
          displayName: 'Alice Admin',
          email: 'alice.admin@axongw.dev',
          accountUrl: 'https://idp.axongw.local/account',
          teams: [
            fakeTeam('team-core', 'Core platform team'),
            fakeTeam('team-edge', 'Edge inference team'),
          ],
        ),
      route: '/profile',
    ),
    'tokens': (bridge: tokensBridge, route: '/tokens'),
    'teams': (bridge: teamsBridge, route: '/teams'),
    'team-detail': (bridge: teamDetailBridge, route: '/teams/team-core'),
    'invite': (bridge: inviteBridge, route: '/invite/axi_preview'),
    'admin-users': (bridge: adminBridge, route: '/admin/users'),
  };
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(_loadFonts);
  setUp(useMemoryPreferences);

  testWidgets('captures screens when AXON_CAPTURE_DIR is set', (tester) async {
    final dir = Platform.environment['AXON_CAPTURE_DIR'];
    if (dir == null || dir.isEmpty) {
      markTestSkipped('AXON_CAPTURE_DIR is not set');
      return;
    }
    Directory(dir).createSync(recursive: true);

    for (final entry in _scenarios().entries) {
      for (final size in [
        const Size(360, 800),
        const Size(768, 1024),
        const Size(1280, 800),
      ]) {
        for (final brightness in [Brightness.light, Brightness.dark]) {
          final captureKey = GlobalKey();
          tester.view.physicalSize = size;
          tester.view.devicePixelRatio = 1;
          await tester.pumpWidget(const SizedBox());
          await tester.pump();
          await tester.pumpWidget(
            ProviderScope(
              retry: noProviderRetry,
              overrides: [
                bridgeProvider.overrideWithValue(entry.value.bridge),
                appConfigProvider.overrideWithValue(
                  const AppConfig(
                    env: AppEnv.development,
                    defaultApiBaseUrl: 'https://axongw.local:44410',
                  ),
                ),
              ],
              child: RepaintBoundary(key: captureKey, child: const AxonApp()),
            ),
          );
          for (var i = 0; i < 8; i++) {
            await tester.pump(const Duration(milliseconds: 50));
          }
          final container = ProviderScope.containerOf(
            tester.element(find.byType(AxonApp)),
          );
          final route = entry.value.route;
          if (route != null) {
            container.read(routerProvider).go(route);
            for (var i = 0; i < 8; i++) {
              await tester.pump(const Duration(milliseconds: 50));
            }
          }
          await container
              .read(themeControllerProvider.notifier)
              .setMode(
                brightness == Brightness.dark
                    ? ThemeMode.dark
                    : ThemeMode.light,
              );
          await tester.pump();
          await tester.pump(const Duration(milliseconds: 300));
          await tester.pump(const Duration(milliseconds: 200));
          final boundary =
              captureKey.currentContext!.findRenderObject()
                  as RenderRepaintBoundary;
          final bytes = await tester.runAsync(() async {
            final image = await boundary.toImage(pixelRatio: 1);
            final data = await image.toByteData(format: ImageByteFormat.png);
            image.dispose();
            return data;
          });
          if (bytes != null) {
            final name =
                '${entry.key}-${size.width.toInt()}-${brightness.name}.png';
            File('$dir/$name').writeAsBytesSync(bytes.buffer.asUint8List());
          }
        }
      }
    }
    tester.view.resetPhysicalSize();
    tester.view.resetDevicePixelRatio();
  });
}
