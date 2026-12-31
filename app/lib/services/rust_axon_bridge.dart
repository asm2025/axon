import 'package:flutter/services.dart';
import 'package:flutter_secure_storage/flutter_secure_storage.dart';
import 'package:flutter_web_auth_2/flutter_web_auth_2.dart';
import 'package:path_provider/path_provider.dart';
import 'package:url_launcher/url_launcher.dart';

import '../bridge/api.dart' as rust;
import '../bridge/api/types.dart';
import '../bridge/frb_generated.dart';
import '../config/app_config.dart';
import 'axon_bridge.dart';

class PluginSecureStorage implements SecureStorage {
  PluginSecureStorage([FlutterSecureStorage? storage])
    : _storage =
          storage ??
          const FlutterSecureStorage(
            mOptions: MacOsOptions(usesDataProtectionKeychain: false),
          );

  final FlutterSecureStorage _storage;

  @override
  Future<String?> read(String key) => _storage.read(key: key);

  @override
  Future<void> write(String key, String value) =>
      _storage.write(key: key, value: value);

  @override
  Future<void> delete(String key) => _storage.delete(key: key);
}

/// The production bridge over the flutter_rust_bridge bindings.
class RustAxonBridge implements AxonBridge {
  RustAxonBridge({
    SecureStorage? storage,
    Future<String> Function()? supportDir,
    Future<bool> Function(Uri url)? launcher,
    Future<String> Function(String url, String callbackUri)? mobileAuth,
  }) : _storage = storage ?? PluginSecureStorage(),
       _supportDir =
           supportDir ??
           (() async => (await getApplicationSupportDirectory()).path),
       _launcher =
           launcher ??
           ((url) => launchUrl(url, mode: LaunchMode.externalApplication)),
       _mobileAuth = mobileAuth ?? _defaultMobileAuth;

  final SecureStorage _storage;
  final Future<String> Function() _supportDir;
  final Future<bool> Function(Uri url) _launcher;
  final Future<String> Function(String url, String callbackUri) _mobileAuth;
  rust.AxonSession? _session;

  static Future<String> _defaultMobileAuth(String url, String callbackUri) {
    final scheme = Uri.parse(callbackUri).scheme;
    return FlutterWebAuth2.authenticate(url: url, callbackUrlScheme: scheme);
  }

  rust.AxonSession get _active =>
      _session ?? (throw StateError('the bridge session is not open'));

  @override
  Future<void> init() async {
    await RustLib.init();
    await rust.initApp();
  }

  @override
  Future<String> validateServerUrl(String raw) =>
      rust.validateServerUrl(raw: raw);

  @override
  Future<BridgeAuthConfig> discoverAuthConfig(String serverUrl) =>
      rust.discoverAuthConfig(serverUrl: serverUrl);

  @override
  Future<void> openSession(AppConfig config, String serverUrl) async {
    final dir = await _supportDir();
    final callbacks = createStorageCallbacks(_storage);
    _session = await rust.createSession(
      env: config.env.name,
      serverUrl: serverUrl,
      supportDir: dir,
      getSecret: callbacks.getSecret,
      setSecret: callbacks.setSecret,
      deleteSecret: callbacks.deleteSecret,
    );
  }

  @override
  Future<BridgeAuthConfig> authConfig() => _active.authConfig();

  @override
  Future<bool> isSignedIn() => _active.isSignedIn();

  @override
  Future<BridgeMe> me() => _active.me();

  @override
  Future<void> signInWithApiKey(String key) =>
      _active.signInWithApiKey(key: key);

  @override
  Future<BridgeDesktopPkceStart> startDesktopPkce() =>
      _active.startDesktopPkce();

  @override
  Future<void> waitDesktopPkce(String pendingId) =>
      _active.waitDesktopPkce(pendingId: pendingId);

  @override
  Future<void> cancelDesktopPkce(String pendingId) =>
      _active.cancelDesktopPkce(pendingId: pendingId);

  @override
  Future<BridgePkceStart> startMobilePkce(String redirectUri) =>
      _active.startMobilePkce(redirectUri: redirectUri);

  @override
  Future<void> cancelMobilePkce(String pendingId) =>
      _active.cancelMobilePkce(pendingId: pendingId);

  @override
  Future<void> completeMobilePkce(String pendingId, String callbackUrl) =>
      _active.completeMobilePkce(
        pendingId: pendingId,
        callbackUrl: callbackUrl,
      );

  @override
  Future<void> openExternalUrl(String url) async {
    final launched = await _launcher(Uri.parse(url));
    if (!launched) throw PlatformException(code: 'open_url_failed');
  }

  @override
  Future<String> openMobileAuth(String url, String callbackUri) =>
      _mobileAuth(url, callbackUri);

  @override
  Future<BridgeSignOutResult> signOut({String? logoutRedirectUri}) =>
      _active.signOut(logoutRedirectUri: logoutRedirectUri);

  @override
  Future<BridgeSignOutResult> signOutLocal() async {
    // A server URL that never opened a session, such as a corrupt saved one, has nothing to clear.
    final session = _session;
    if (session == null) {
      return const BridgeSignOutResult(
        wasSignedIn: false,
        revocation: BridgeRevocation.notApplicable,
      );
    }
    return session.signOutLocal();
  }

  @override
  Future<void> waitDesktopLogout(String pendingId) =>
      _active.waitDesktopLogout(pendingId: pendingId);

  @override
  Future<void> cancelDesktopLogout(String pendingId) =>
      _active.cancelDesktopLogout(pendingId: pendingId);

  @override
  Future<void> cancelMobileLogout(String pendingId) =>
      _active.cancelMobileLogout(pendingId: pendingId);

  @override
  Future<void> completeMobileLogout(String pendingId, String callbackUrl) =>
      _active.completeMobileLogout(
        pendingId: pendingId,
        callbackUrl: callbackUrl,
      );

  @override
  Future<BridgeUserPage> users({
    String? search,
    UserStatus? status,
    int? page,
    int? pageSize,
  }) => _active.users(
    search: search,
    status: status,
    page: page == null ? null : BigInt.from(page),
    pageSize: pageSize == null ? null : BigInt.from(pageSize),
  );

  @override
  Future<void> deleteMe(String confirmDisplayName) =>
      _active.deleteMe(confirmDisplayName: confirmDisplayName);

  @override
  Future<List<BridgeToken>> tokens() => _active.tokens();

  @override
  Future<BridgeCreatedToken> createToken({
    required String name,
    String? teamId,
    String? expiresAt,
  }) => _active.createToken(name: name, teamId: teamId, expiresAt: expiresAt);

  @override
  Future<void> revokeToken(String id) => _active.revokeToken(id: id);

  @override
  Future<List<BridgeTeamMembership>> teams() => _active.teams();

  @override
  Future<BridgeTeam> createTeam(String name) => _active.createTeam(name: name);

  @override
  Future<BridgeTeamDetail> team(String id) => _active.team(id: id);

  @override
  Future<BridgeTeam> renameTeam(String id, String name) =>
      _active.renameTeam(id: id, name: name);

  @override
  Future<void> deleteTeam(String id, String confirmName) =>
      _active.deleteTeam(id: id, confirmName: confirmName);

  @override
  Future<List<BridgeInvite>> invites(String id) => _active.invites(id: id);

  @override
  Future<BridgeCreatedInvite> createInvite(String id, {String? email}) =>
      _active.createInvite(id: id, email: email);

  @override
  Future<void> revokeInvite(String id, String inviteId) =>
      _active.revokeInvite(id: id, inviteId: inviteId);

  @override
  Future<BridgeInvitePreview> inspectInvite(String code) =>
      _active.inspectInvite(code: code);

  @override
  Future<BridgeTeamMembership> redeemInvite(String code) =>
      _active.redeemInvite(code: code);

  @override
  Future<void> setMemberRole(String id, String userId, TeamRole role) =>
      _active.setMemberRole(id: id, userId: userId, role: role);

  @override
  Future<void> removeMember(String id, String userId) =>
      _active.removeMember(id: id, userId: userId);

  @override
  Future<BridgeUserDetail> user(String id) => _active.user(id: id);

  @override
  Future<BridgeUser> updateUser(
    String id, {
    UserRole? role,
    UserStatus? status,
  }) => _active.updateUser(id: id, role: role, status: status);

  @override
  Future<void> deleteUser(String id) => _active.deleteUser(id: id);

  @override
  Future<BridgeOwnerlessTeamPage> ownerlessTeams({int? page, int? pageSize}) =>
      _active.ownerlessTeams(
        page: page == null ? null : BigInt.from(page),
        pageSize: pageSize == null ? null : BigInt.from(pageSize),
      );

  @override
  Future<void> makeTeamOwner(String id, String userId) =>
      _active.makeTeamOwner(id: id, userId: userId);

  @override
  Future<void> removeTeamOwner(String id, String userId) =>
      _active.removeTeamOwner(id: id, userId: userId);

  @override
  Future<void> deleteOwnerlessTeam(String id, String confirmName) =>
      _active.deleteOwnerlessTeam(id: id, confirmName: confirmName);
}
