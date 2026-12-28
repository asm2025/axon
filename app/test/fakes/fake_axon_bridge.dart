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
  String displayName = 'Alice Admin',
  UserRole role = UserRole.admin,
  UserStatus status = UserStatus.active,
  List<BridgeTeamMembership> teams = const [],
}) => BridgeMe(
  user: BridgeUser(
    id: '0190e8a0-0000-7000-8000-000000000001',
    displayName: displayName,
    emailVerified: true,
    role: role,
    status: status,
    createdAt: '2026-01-01T00:00:00Z',
  ),
  teams: teams,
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
    calls.add('users:${status?.name ?? ''}:${pageSize ?? ''}');
    await usersGate?.future;
    if (usersError != null) throw usersError!;
    return usersPage;
  }
}
