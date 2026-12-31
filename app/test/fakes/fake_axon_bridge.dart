import 'dart:async';

import 'package:axon/bridge/api/types.dart';
import 'package:axon/bridge/error.dart';
import 'package:axon/config/app_config.dart';
import 'package:axon/services/axon_bridge.dart';

const fakeOidcConfig = BridgeOidcConfig(
  issuer: 'https://idp.example',
  audiences: ['axon-test'],
  scopes: ['openid', 'profile', 'email', 'offline_access'],
  webClientId: 'web',
  appClientId: 'app',
  cliClientId: 'cli',
);

BridgeMe fakeMe({
  String id = '0190e8a0-0000-7000-8000-000000000001',
  String displayName = 'Alice Admin',
  String? email = 'alice@axongw.dev',
  bool emailVerified = true,
  UserRole role = UserRole.admin,
  UserStatus status = UserStatus.active,
  List<BridgeTeamMembership> teams = const [],
  String? accountUrl,
}) => BridgeMe(
  user: BridgeUser(
    id: id,
    displayName: displayName,
    email: email,
    emailVerified: emailVerified,
    role: role,
    status: status,
    createdAt: '2026-01-01T00:00:00Z',
  ),
  teams: teams,
  accountUrl: accountUrl,
);

BridgeTeamMembership fakeTeam(String id, String name) => BridgeTeamMembership(
  team: BridgeTeam(id: id, name: name, createdAt: '2026-01-01T00:00:00Z'),
  role: TeamRole.member,
);

class FakeAxonBridge implements AxonBridge {
  FakeAxonBridge({
    this.authConfigValue = const BridgeAuthConfig(
      mode: AuthMode.oidc,
      oidc: fakeOidcConfig,
    ),
  });

  BridgeAuthConfig authConfigValue;
  bool signedIn = false;
  BridgeMe? meValue;
  Object? meError;
  Future<BridgeMe> Function()? meHandler;
  Object? signInApiKeyError;
  BridgeSignOutResult signOutResult = const BridgeSignOutResult(
    wasSignedIn: true,
    revocation: BridgeRevocation.revoked,
  );
  Object? signOutError;
  bool failLogoutWait = false;
  String? waitDesktopTimeout;
  bool blockDesktopWait = false;
  Completer<void>? desktopWaitCompleter;

  /// The browser callback already arrived, so a cancel changes nothing, as in the Rust bridge.
  bool desktopCallbackArrived = false;
  Completer<void>? apiKeyGate;
  Completer<void>? completeMobileGate;
  Completer<void>? signOutGate;
  Completer<void>? usersGate;
  bool blockStartDesktop = false;
  Completer<void>? startDesktopCompleter;
  bool blockMobileAuth = false;
  Completer<void>? mobileAuthCompleter;
  Object? openExternalUrlError;
  Object? signOutLocalError;
  Object? waitDesktopError;
  Object? waitMobileError;
  Object? completeMobileError;
  Object? waitLogoutError;
  Object? completeMobileLogoutError;
  String mobileCallback =
      'io.github.asm2025.axon.dev:/auth/callback?code=test&state=test';
  String logoutCallback = 'io.github.asm2025.axon.dev:/auth/logout?state=test';
  BridgeUserPage usersPage = BridgeUserPage(
    items: const [],
    total: BigInt.zero,
    page: BigInt.one,
    pageSize: BigInt.one,
  );
  Object? usersError;
  Object? discoverError;
  Object? validateError;
  Object? openSessionError;
  final List<String> calls = <String>[];

  Future<BridgeUserPage> Function({
    String? search,
    UserStatus? status,
    int? page,
    int? pageSize,
  })?
  usersHandler;

  // C6 surface.
  Object? deleteMeError;
  Completer<void>? deleteMeGate;
  Future<void> Function(String confirmDisplayName)? deleteMeHandler;

  List<BridgeToken> tokensValue = const [];
  Object? tokensError;
  Completer<void>? tokensGate;
  Future<List<BridgeToken>> Function()? tokensHandler;

  BridgeCreatedToken createdTokenValue = const BridgeCreatedToken(
    token: BridgeToken(
      id: 'token-1',
      name: 'ci-runner',
      prefix: 'axk_1a2b3c4d',
      createdAt: '2026-01-01T00:00:00Z',
    ),
    secret: 'axk_1a2b3c4d_secret',
  );
  Object? createTokenError;
  Completer<void>? createTokenGate;
  Future<BridgeCreatedToken> Function({
    required String name,
    String? teamId,
    String? expiresAt,
  })?
  createTokenHandler;

  Object? revokeTokenError;
  Completer<void>? revokeTokenGate;

  List<BridgeTeamMembership> teamsValue = const [];
  Object? teamsError;
  Future<List<BridgeTeamMembership>> Function()? teamsHandler;

  BridgeTeam createdTeamValue = const BridgeTeam(
    id: 'team-new',
    name: 'Core',
    createdAt: '2026-01-01T00:00:00Z',
  );
  Object? createTeamError;
  Future<BridgeTeam> Function(String name)? createTeamHandler;

  Map<String, BridgeTeamDetail> teamDetails = {};
  Map<String, Object?> teamDetailErrors = {};
  Completer<void>? teamGate;
  Object? renameTeamError;
  Object? deleteTeamError;
  Object? setMemberRoleError;
  Object? removeMemberError;

  Map<String, List<BridgeInvite>> invitesValue = {};
  Map<String, Object?> invitesErrors = {};
  BridgeCreatedInvite createdInviteValue = BridgeCreatedInvite(
    invite: const BridgeInvite(
      id: 'invite-1',
      teamId: 't1',
      createdBy: 'user-1',
      expiresAt: '2026-02-01T00:00:00Z',
      createdAt: '2026-01-01T00:00:00Z',
    ),
    code: 'axi_secret',
  );
  Object? createInviteError;
  Completer<void>? createInviteGate;
  Future<BridgeCreatedInvite> Function({required String id, String? email})?
  createInviteHandler;
  Object? revokeInviteError;

  Map<String, BridgeInvitePreview> invitePreviews = {};
  Object? inspectInviteError;
  Future<BridgeInvitePreview> Function(String code)? inspectInviteHandler;

  Map<String, BridgeTeamMembership> redeemValues = {};
  Object? redeemInviteError;
  Completer<void>? redeemInviteGate;
  Future<BridgeTeamMembership> Function(String code)? redeemInviteHandler;

  Map<String, BridgeUserDetail> userDetails = {};
  Map<String, Object?> userErrors = {};
  Object? updateUserError;
  Completer<void>? updateUserGate;
  Future<BridgeUser> Function(String id, {UserRole? role, UserStatus? status})?
  updateUserHandler;
  Object? deleteUserError;
  Completer<void>? deleteUserGate;

  BridgeOwnerlessTeamPage ownerlessTeamsPage = BridgeOwnerlessTeamPage(
    items: const [],
    total: BigInt.zero,
    page: BigInt.one,
    pageSize: BigInt.from(20),
  );
  Object? ownerlessTeamsError;
  Future<BridgeOwnerlessTeamPage> Function({int? page, int? pageSize})?
  ownerlessTeamsHandler;
  Object? makeTeamOwnerError;
  Object? removeTeamOwnerError;
  Object? deleteOwnerlessTeamError;

  List<BridgeUser> usersList = const [];

  @override
  Future<void> init() async => calls.add('init');

  @override
  Future<String> validateServerUrl(String raw) async {
    calls.add('validate:$raw');
    if (validateError != null) throw validateError!;
    if (raw.toLowerCase().startsWith('http://') &&
        !raw.contains('127.0.0.1') &&
        !raw.contains('localhost')) {
      throw const ApiError(kind: ApiErrorKind.invalidUrl, title: 'invalid');
    }
    return raw.endsWith('/') ? raw.substring(0, raw.length - 1) : raw;
  }

  @override
  Future<BridgeAuthConfig> discoverAuthConfig(String serverUrl) async {
    calls.add('discover:$serverUrl');
    if (discoverError != null) throw discoverError!;
    if (serverUrl.contains('unreachable')) {
      throw const ApiError(kind: ApiErrorKind.network, title: 'unreachable');
    }
    return authConfigValue;
  }

  @override
  Future<void> openSession(AppConfig config, String serverUrl) async {
    calls.add('openSession:${config.env.name}:$serverUrl');
    if (openSessionError != null) throw openSessionError!;
  }

  @override
  Future<BridgeAuthConfig> authConfig() async {
    calls.add('authConfig');
    return authConfigValue;
  }

  @override
  Future<bool> isSignedIn() async {
    calls.add('isSignedIn');
    return signedIn;
  }

  @override
  Future<BridgeMe> me() async {
    calls.add('me');
    if (meHandler != null) return meHandler!();
    if (meError != null) throw meError!;
    return meValue ?? fakeMe();
  }

  @override
  Future<void> signInWithApiKey(String key) async {
    calls.add('signInWithApiKey');
    await apiKeyGate?.future;
    if (signInApiKeyError != null) throw signInApiKeyError!;
    signedIn = true;
  }

  @override
  Future<BridgeDesktopPkceStart> startDesktopPkce() async {
    calls.add('startDesktopPkce');
    if (blockStartDesktop) {
      startDesktopCompleter = Completer<void>();
      await startDesktopCompleter!.future;
    }
    return const BridgeDesktopPkceStart(
      pendingId: 'desktop-pending',
      authorizationUrl: 'https://idp.example/authorize?state=desktop',
    );
  }

  @override
  Future<void> waitDesktopPkce(String pendingId) async {
    calls.add('waitDesktopPkce:$pendingId');
    if (blockDesktopWait) {
      desktopWaitCompleter = Completer<void>();
      await desktopWaitCompleter!.future;
    }
    if (waitDesktopTimeout != null) {
      throw ApiError(kind: ApiErrorKind.timeout, title: waitDesktopTimeout!);
    }
    if (waitDesktopError != null) throw waitDesktopError!;
    signedIn = true;
  }

  @override
  Future<void> cancelDesktopPkce(String pendingId) async {
    calls.add('cancelDesktopPkce:$pendingId');
    if (desktopCallbackArrived) return;
    if (desktopWaitCompleter != null && !desktopWaitCompleter!.isCompleted) {
      waitDesktopError = const ApiError(
        kind: ApiErrorKind.canceled,
        title: 'canceled',
      );
      desktopWaitCompleter!.complete();
    }
  }

  @override
  Future<BridgePkceStart> startMobilePkce(String redirectUri) async {
    calls.add('startMobilePkce:$redirectUri');
    return BridgePkceStart(
      pendingId: 'mobile-pending',
      authorizationUrl: Uri.parse(
        'https://idp.example/authorize?redirect_uri=$redirectUri',
      ).toString(),
    );
  }

  @override
  Future<void> cancelMobilePkce(String pendingId) async {
    calls.add('cancelMobilePkce:$pendingId');
  }

  @override
  Future<void> completeMobilePkce(String pendingId, String callbackUrl) async {
    calls.add('completeMobilePkce:$pendingId:$callbackUrl');
    await completeMobileGate?.future;
    if (completeMobileError != null) throw completeMobileError!;
    signedIn = true;
  }

  @override
  Future<void> openExternalUrl(String url) async {
    calls.add('openExternalUrl:$url');
    if (openExternalUrlError != null) throw openExternalUrlError!;
  }

  @override
  Future<String> openMobileAuth(String url, String callbackUri) async {
    calls.add('openMobileAuth:$url:$callbackUri');
    if (blockMobileAuth) {
      mobileAuthCompleter = Completer<void>();
      await mobileAuthCompleter!.future;
    }
    if (waitMobileError != null) throw waitMobileError!;
    return callbackUri.contains('/auth/logout')
        ? logoutCallback
        : mobileCallback;
  }

  @override
  Future<BridgeSignOutResult> signOut({String? logoutRedirectUri}) async {
    calls.add('signOut:${logoutRedirectUri ?? ''}');
    await signOutGate?.future;
    if (signOutError != null) throw signOutError!;
    signedIn = false;
    return signOutResult;
  }

  @override
  Future<BridgeSignOutResult> signOutLocal() async {
    calls.add('signOutLocal');
    if (signOutLocalError != null) throw signOutLocalError!;
    signedIn = false;
    return const BridgeSignOutResult(
      wasSignedIn: true,
      revocation: BridgeRevocation.revoked,
    );
  }

  @override
  Future<void> waitDesktopLogout(String pendingId) async {
    calls.add('waitDesktopLogout:$pendingId');
    if (failLogoutWait) {
      throw const ApiError(kind: ApiErrorKind.canceled, title: 'canceled');
    }
    if (waitLogoutError != null) throw waitLogoutError!;
  }

  @override
  Future<void> cancelDesktopLogout(String pendingId) async {
    calls.add('cancelDesktopLogout:$pendingId');
  }

  @override
  Future<void> cancelMobileLogout(String pendingId) async {
    calls.add('cancelMobileLogout:$pendingId');
  }

  @override
  Future<void> completeMobileLogout(
    String pendingId,
    String callbackUrl,
  ) async {
    calls.add('completeMobileLogout:$pendingId:$callbackUrl');
    if (completeMobileLogoutError != null) throw completeMobileLogoutError!;
  }

  @override
  Future<BridgeUserPage> users({
    String? search,
    UserStatus? status,
    int? page,
    int? pageSize,
  }) async {
    calls.add(
      'users:${search ?? ''}:${status?.name ?? ''}:${page ?? ''}:${pageSize ?? ''}',
    );
    await usersGate?.future;
    if (usersError != null) throw usersError!;
    if (usersHandler != null) {
      return usersHandler!(
        search: search,
        status: status,
        page: page,
        pageSize: pageSize,
      );
    }
    return usersPage;
  }

  @override
  Future<void> deleteMe(String confirmDisplayName) async {
    calls.add('deleteMe:$confirmDisplayName');
    await deleteMeGate?.future;
    if (deleteMeHandler != null) return deleteMeHandler!(confirmDisplayName);
    if (deleteMeError != null) throw deleteMeError!;
  }

  @override
  Future<List<BridgeToken>> tokens() async {
    calls.add('tokens');
    await tokensGate?.future;
    if (tokensError != null) throw tokensError!;
    if (tokensHandler != null) return tokensHandler!();
    return tokensValue;
  }

  @override
  Future<BridgeCreatedToken> createToken({
    required String name,
    String? teamId,
    String? expiresAt,
  }) async {
    calls.add('createToken:$name:${teamId ?? ''}:${expiresAt ?? ''}');
    await createTokenGate?.future;
    if (createTokenError != null) throw createTokenError!;
    if (createTokenHandler != null) {
      return createTokenHandler!(
        name: name,
        teamId: teamId,
        expiresAt: expiresAt,
      );
    }
    return createdTokenValue;
  }

  @override
  Future<void> revokeToken(String id) async {
    calls.add('revokeToken:$id');
    await revokeTokenGate?.future;
    if (revokeTokenError != null) throw revokeTokenError!;
    tokensValue = tokensValue.where((t) => t.id != id).toList();
  }

  @override
  Future<List<BridgeTeamMembership>> teams() async {
    calls.add('teams');
    if (teamsError != null) throw teamsError!;
    if (teamsHandler != null) return teamsHandler!();
    return teamsValue;
  }

  @override
  Future<BridgeTeam> createTeam(String name) async {
    calls.add('createTeam:$name');
    if (createTeamError != null) throw createTeamError!;
    if (createTeamHandler != null) return createTeamHandler!(name);
    return BridgeTeam(
      id: createdTeamValue.id,
      name: name,
      createdAt: createdTeamValue.createdAt,
    );
  }

  @override
  Future<BridgeTeamDetail> team(String id) async {
    calls.add('team:$id');
    await teamGate?.future;
    final error = teamDetailErrors[id];
    if (error != null) throw error;
    final detail = teamDetails[id];
    if (detail != null) return detail;
    throw const ApiError(
      kind: ApiErrorKind.problem,
      code: ErrorCode.notFound,
      title: 'Not found',
      status: 404,
    );
  }

  @override
  Future<BridgeTeam> renameTeam(String id, String name) async {
    calls.add('renameTeam:$id:$name');
    if (renameTeamError != null) throw renameTeamError!;
    final detail = teamDetails[id];
    if (detail != null) {
      final updated = BridgeTeam(
        id: id,
        name: name,
        createdAt: detail.team.createdAt,
      );
      teamDetails[id] = BridgeTeamDetail(
        team: updated,
        role: detail.role,
        members: detail.members,
      );
      teamsValue = [
        for (final m in teamsValue)
          if (m.team.id == id)
            BridgeTeamMembership(team: updated, role: m.role)
          else
            m,
      ];
      return updated;
    }
    return BridgeTeam(id: id, name: name, createdAt: '2026-01-01T00:00:00Z');
  }

  @override
  Future<void> deleteTeam(String id, String confirmName) async {
    calls.add('deleteTeam:$id:$confirmName');
    if (deleteTeamError != null) throw deleteTeamError!;
    teamsValue = teamsValue.where((m) => m.team.id != id).toList();
    teamDetails.remove(id);
  }

  @override
  Future<List<BridgeInvite>> invites(String id) async {
    calls.add('invites:$id');
    final error = invitesErrors[id];
    if (error != null) throw error;
    return invitesValue[id] ?? const [];
  }

  @override
  Future<BridgeCreatedInvite> createInvite(String id, {String? email}) async {
    calls.add('createInvite:$id:${email ?? ''}');
    await createInviteGate?.future;
    if (createInviteError != null) throw createInviteError!;
    if (createInviteHandler != null) {
      return createInviteHandler!(id: id, email: email);
    }
    return createdInviteValue;
  }

  @override
  Future<void> revokeInvite(String id, String inviteId) async {
    calls.add('revokeInvite:$id:$inviteId');
    if (revokeInviteError != null) throw revokeInviteError!;
    final list = invitesValue[id];
    if (list != null) {
      invitesValue[id] = list.where((i) => i.id != inviteId).toList();
    }
  }

  @override
  Future<BridgeInvitePreview> inspectInvite(String code) async {
    calls.add('inspectInvite:$code');
    if (inspectInviteError != null) throw inspectInviteError!;
    if (inspectInviteHandler != null) return inspectInviteHandler!(code);
    final preview = invitePreviews[code];
    if (preview != null) return preview;
    return BridgeInvitePreview(
      teamId: 'team-$code',
      teamName: 'Team $code',
      expiresAt: '2099-01-01T00:00:00Z',
    );
  }

  @override
  Future<BridgeTeamMembership> redeemInvite(String code) async {
    calls.add('redeemInvite:$code');
    await redeemInviteGate?.future;
    if (redeemInviteError != null) throw redeemInviteError!;
    if (redeemInviteHandler != null) return redeemInviteHandler!(code);
    final membership = redeemValues[code];
    if (membership != null) return membership;
    final preview = invitePreviews[code];
    return BridgeTeamMembership(
      team: BridgeTeam(
        id: preview?.teamId ?? 'team-$code',
        name: preview?.teamName ?? 'Team $code',
        createdAt: '2026-01-01T00:00:00Z',
      ),
      role: TeamRole.member,
    );
  }

  @override
  Future<void> setMemberRole(String id, String userId, TeamRole role) async {
    calls.add('setMemberRole:$id:$userId:${role.name}');
    if (setMemberRoleError != null) throw setMemberRoleError!;
    final detail = teamDetails[id];
    if (detail != null) {
      final self = userId == meValue?.user.id;
      teamDetails[id] = BridgeTeamDetail(
        team: detail.team,
        role: self ? role : detail.role,
        members: [
          for (final m in detail.members)
            if (m.userId == userId)
              BridgeTeamMember(
                userId: m.userId,
                displayName: m.displayName,
                email: m.email,
                status: m.status,
                role: role,
                joinedAt: m.joinedAt,
              )
            else
              m,
        ],
      );
    }
  }

  @override
  Future<void> removeMember(String id, String userId) async {
    calls.add('removeMember:$id:$userId');
    if (removeMemberError != null) throw removeMemberError!;
    final detail = teamDetails[id];
    if (detail != null) {
      teamDetails[id] = BridgeTeamDetail(
        team: detail.team,
        role: detail.role,
        members: detail.members.where((m) => m.userId != userId).toList(),
      );
    }
  }

  @override
  Future<BridgeUserDetail> user(String id) async {
    calls.add('user:$id');
    final error = userErrors[id];
    if (error != null) throw error;
    final detail = userDetails[id];
    if (detail != null) return detail;
    throw const ApiError(
      kind: ApiErrorKind.problem,
      code: ErrorCode.notFound,
      title: 'Not found',
      status: 404,
    );
  }

  @override
  Future<BridgeUser> updateUser(
    String id, {
    UserRole? role,
    UserStatus? status,
  }) async {
    calls.add('updateUser:$id:${role?.name ?? ''}:${status?.name ?? ''}');
    await updateUserGate?.future;
    if (updateUserError != null) throw updateUserError!;
    if (updateUserHandler != null) {
      return updateUserHandler!(id, role: role, status: status);
    }
    BridgeUser? existing;
    for (final user in [...usersPage.items, ...usersList]) {
      if (user.id == id) {
        existing = user;
        break;
      }
    }
    if (existing != null) {
      return BridgeUser(
        id: existing.id,
        displayName: existing.displayName,
        email: existing.email,
        emailVerified: existing.emailVerified,
        role: role ?? existing.role,
        status: status ?? existing.status,
        lastSeenAt: existing.lastSeenAt,
        createdAt: existing.createdAt,
      );
    }
    return BridgeUser(
      id: id,
      displayName: 'User $id',
      emailVerified: true,
      role: role ?? UserRole.member,
      status: status ?? UserStatus.active,
      createdAt: '2026-01-01T00:00:00Z',
    );
  }

  @override
  Future<void> deleteUser(String id) async {
    calls.add('deleteUser:$id');
    await deleteUserGate?.future;
    if (deleteUserError != null) throw deleteUserError!;
    usersList = usersList.where((u) => u.id != id).toList();
    userDetails.remove(id);
  }

  @override
  Future<BridgeOwnerlessTeamPage> ownerlessTeams({
    int? page,
    int? pageSize,
  }) async {
    calls.add('ownerlessTeams:${page ?? ''}:${pageSize ?? ''}');
    if (ownerlessTeamsError != null) throw ownerlessTeamsError!;
    if (ownerlessTeamsHandler != null) {
      return ownerlessTeamsHandler!(page: page, pageSize: pageSize);
    }
    return ownerlessTeamsPage;
  }

  @override
  Future<void> makeTeamOwner(String id, String userId) async {
    calls.add('makeTeamOwner:$id:$userId');
    if (makeTeamOwnerError != null) throw makeTeamOwnerError!;
  }

  @override
  Future<void> removeTeamOwner(String id, String userId) async {
    calls.add('removeTeamOwner:$id:$userId');
    if (removeTeamOwnerError != null) throw removeTeamOwnerError!;
  }

  @override
  Future<void> deleteOwnerlessTeam(String id, String confirmName) async {
    calls.add('deleteOwnerlessTeam:$id:$confirmName');
    if (deleteOwnerlessTeamError != null) throw deleteOwnerlessTeamError!;
  }
}
