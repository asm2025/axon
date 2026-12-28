import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../bridge/api/types.dart';
import '../config/app_config.dart';

/// The platform secure-storage surface the bridge callbacks use.
abstract class SecureStorage {
  Future<String?> read(String key);
  Future<void> write(String key, String value);
  Future<void> delete(String key);
}

/// The three callbacks passed to the Rust bridge. Exceptions propagate unchanged.
class StorageCallbacks {
  const StorageCallbacks({
    required this.getSecret,
    required this.setSecret,
    required this.deleteSecret,
  });

  final Future<String?> Function(String key) getSecret;
  final Future<void> Function(String key, String value) setSecret;
  final Future<void> Function(String key) deleteSecret;
}

StorageCallbacks createStorageCallbacks(SecureStorage storage) =>
    StorageCallbacks(
      getSecret: (key) => storage.read(key),
      setSecret: (key, value) => storage.write(key, value),
      deleteSecret: (key) => storage.delete(key),
    );

/// The app-facing bridge. Production uses [RustAxonBridge]; tests use a fake.
abstract class AxonBridge {
  Future<void> init();
  Future<String> validateServerUrl(String raw);
  Future<BridgeAuthConfig> discoverAuthConfig(String serverUrl);
  Future<void> openSession(AppConfig config, String serverUrl);
  Future<BridgeAuthConfig> authConfig();
  Future<bool> isSignedIn();
  Future<BridgeMe> me();
  Future<void> signInWithApiKey(String key);
  Future<BridgeDesktopPkceStart> startDesktopPkce();
  Future<void> waitDesktopPkce(String pendingId);
  Future<void> cancelDesktopPkce(String pendingId);
  Future<BridgePkceStart> startMobilePkce(String redirectUri);
  Future<void> cancelMobilePkce(String pendingId);
  Future<void> completeMobilePkce(String pendingId, String callbackUrl);
  Future<void> openExternalUrl(String url);
  Future<String> openMobileAuth(String url, String callbackUri);
  Future<BridgeSignOutResult> signOut({String? logoutRedirectUri});
  Future<BridgeSignOutResult> signOutLocal();
  Future<void> waitDesktopLogout(String pendingId);
  Future<void> cancelDesktopLogout(String pendingId);
  Future<void> cancelMobileLogout(String pendingId);
  Future<void> completeMobileLogout(String pendingId, String callbackUrl);
  Future<BridgeUserPage> users({
    String? search,
    UserStatus? status,
    int? page,
    int? pageSize,
  });
}

final bridgeProvider = Provider<AxonBridge>(
  (ref) => throw UnimplementedError('bridge override'),
);
