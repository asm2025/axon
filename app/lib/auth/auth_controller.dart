import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../bridge/api/types.dart';
import '../bridge/error.dart';
import '../services/axon_bridge.dart';
import '../services/preferences.dart';
import 'auth_state.dart';

final authControllerProvider = NotifierProvider<AuthController, AuthState>(
  AuthController.new,
);

class AuthController extends Notifier<AuthState> {
  String _serverUrl = '';
  BridgeAuthConfig? _authConfig;
  String? _pendingDesktopId;
  BridgeMe? _lastMe;

  String get serverUrl => _serverUrl;
  BridgeAuthConfig? get authConfig => _authConfig;
  bool get isMobilePlatform =>
      defaultTargetPlatform == TargetPlatform.android ||
      defaultTargetPlatform == TargetPlatform.iOS;

  @override
  AuthState build() {
    final config = ref.read(appConfigProvider);
    _serverUrl = config.defaultApiBaseUrl;
    _authConfig = null;
    _lastMe = null;
    unawaited(_bootstrap());
    return const AuthBootstrapping();
  }

  Future<void> _bootstrap() async {
    try {
      final config = ref.read(appConfigProvider);
      String? saved;
      try {
        saved = await ref
            .read(preferencesProvider)
            .getString(config.prefKey('server_url'));
      } catch (_) {}
      final url = saved ?? config.defaultApiBaseUrl;
      _serverUrl = url;
      final bridge = ref.read(bridgeProvider);
      await bridge.openSession(config, url);
      _authConfig = await bridge.authConfig();
      final signedIn = await bridge.isSignedIn();
      if (!signedIn) {
        state = AuthUnauthenticated();
        return;
      }
      state = const AuthLoadingProfile();
      await _loadProfile();
    } catch (error) {
      _onBootstrapError(error);
    }
  }

  void _onBootstrapError(Object error) {
    final api = _asApiError(error);
    if (api.kind == ApiErrorKind.notSignedIn) {
      state = AuthUnauthenticated();
      return;
    }
    state = AuthBootstrapError(api);
  }

  Future<void> retryBootstrap() async {
    state = const AuthBootstrapping();
    await _bootstrap();
  }

  Future<void> retryLoadProfile() async {
    state = const AuthLoadingProfile();
    await _loadProfile();
  }

  Future<bool> _loadProfile() async {
    try {
      final me = await ref.read(bridgeProvider).me();
      _lastMe = me;
      switch (me.user.status) {
        case UserStatus.disabled:
          state = const AuthDisabled();
        case UserStatus.pending:
          state = AuthPending(me);
        default:
          state = AuthAuthenticated(me);
      }
      return false;
    } catch (error) {
      final api = _asApiError(error);
      if (api.code == ErrorCode.accountDisabled) {
        state = AuthDisabled(error: api);
      } else if (api.code == ErrorCode.accountPending) {
        final me = _lastMe;
        if (me != null) {
          state = AuthPending(me);
        } else {
          state = AuthBootstrapError(api);
        }
      } else if (api.kind == ApiErrorKind.notSignedIn ||
          api.code == ErrorCode.unauthenticated) {
        state = AuthUnauthenticated(message: 'session-ended');
      } else {
        state = AuthBootstrapError(api);
      }
      return true;
    }
  }

  ApiError _asApiError(Object error) {
    if (error is ApiError) return error;
    if (error is PlatformException) {
      return ApiError(kind: ApiErrorKind.internal, title: error.code);
    }
    return ApiError(kind: ApiErrorKind.internal, title: error.toString());
  }

  Future<ApiError?> signInWithApiKey(String key) async {
    state = const AuthSigningIn();
    try {
      await ref.read(bridgeProvider).signInWithApiKey(key);
      await _loadProfile();
      return null;
    } catch (error) {
      final api = _asApiError(error);
      state = AuthUnauthenticated();
      return api;
    }
  }

  Future<void> signInOidc() async {
    final bridge = ref.read(bridgeProvider);
    final config = ref.read(appConfigProvider);
    state = AuthSigningIn(desktop: !isMobilePlatform);
    try {
      if (isMobilePlatform) {
        final start = await bridge.startMobilePkce(config.callbackUri);
        final callback = await bridge.openMobileAuth(
          start.authorizationUrl,
          config.callbackUri,
        );
        await bridge.completeMobilePkce(start.pendingId, callback);
      } else {
        final start = await bridge.startDesktopPkce();
        _pendingDesktopId = start.pendingId;
        await bridge.openExternalUrl(start.authorizationUrl);
        await bridge.waitDesktopPkce(start.pendingId);
        _pendingDesktopId = null;
      }
      await _loadProfile();
    } catch (error) {
      _pendingDesktopId = null;
      final api = _asApiError(error);
      if (api.kind == ApiErrorKind.canceled ||
          api.kind == ApiErrorKind.timeout) {
        state = AuthUnauthenticated();
      } else {
        state = AuthUnauthenticated(message: api.title);
      }
    }
  }

  Future<void> cancelSignIn() async {
    final pending = _pendingDesktopId;
    _pendingDesktopId = null;
    if (pending != null) {
      try {
        await ref.read(bridgeProvider).cancelDesktopPkce(pending);
      } catch (_) {}
    }
    if (state is AuthSigningIn) {
      state = AuthUnauthenticated();
    }
  }

  Future<void> signOut() async {
    state = const AuthSigningOut();
    final bridge = ref.read(bridgeProvider);
    final config = ref.read(appConfigProvider);
    try {
      final result = await bridge.signOut(
        logoutRedirectUri: isMobilePlatform ? config.logoutUri : null,
      );
      final endUrl = result.endSessionUrl;
      final pending = result.logoutPendingId;
      if (endUrl != null && pending != null) {
        try {
          if (isMobilePlatform) {
            final callback = await bridge.openMobileAuth(
              endUrl,
              config.logoutUri,
            );
            await bridge.completeMobileLogout(pending, callback);
          } else {
            await bridge.openExternalUrl(endUrl);
            await bridge.waitDesktopLogout(pending);
          }
        } catch (_) {
          if (!isMobilePlatform) {
            try {
              await bridge.cancelDesktopLogout(pending);
            } catch (_) {}
          }
        }
      }
    } catch (_) {
      // Local sign-out is best effort from the UI's point of view.
    }
    _lastMe = null;
    state = AuthUnauthenticated();
  }

  Future<ApiError?> changeServer(String raw) async {
    final bridge = ref.read(bridgeProvider);
    try {
      final canonical = await bridge.validateServerUrl(raw);
      final discovered = await bridge.discoverAuthConfig(canonical);
      try {
        await bridge.signOut();
      } catch (_) {}
      final config = ref.read(appConfigProvider);
      await ref
          .read(preferencesProvider)
          .setString(config.prefKey('server_url'), canonical);
      _serverUrl = canonical;
      _authConfig = discovered;
      await bridge.openSession(config, canonical);
      _lastMe = null;
      state = AuthUnauthenticated();
      return null;
    } catch (error) {
      return _asApiError(error);
    }
  }

  Future<bool> refreshMe() async {
    try {
      final me = await ref.read(bridgeProvider).me();
      _lastMe = me;
      switch (me.user.status) {
        case UserStatus.disabled:
          state = const AuthDisabled();
          return false;
        case UserStatus.pending:
          state = AuthPending(me);
          return true;
        default:
          state = AuthAuthenticated(me);
          return false;
      }
    } catch (error) {
      handleError(error);
      return false;
    }
  }

  /// The one entry point for bridge errors of calls made while signed in. Returns the error when
  /// the screen that made the call should show it.
  ApiError? handleError(Object error) {
    final api = _asApiError(error);
    if (api.kind == ApiErrorKind.notSignedIn ||
        api.code == ErrorCode.unauthenticated) {
      _lastMe = null;
      state = AuthUnauthenticated(message: 'session-ended');
      return null;
    }
    if (api.code == ErrorCode.accountDisabled) {
      state = AuthDisabled(error: api);
      return null;
    }
    if (api.code == ErrorCode.accountPending) {
      final me = _lastMe;
      if (me != null) {
        state = AuthPending(me);
        return null;
      }
    }
    return api;
  }
}
