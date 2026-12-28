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
  String? _pendingMobileId;
  String? _pendingLogoutId;
  bool _pendingLogoutMobile = false;
  int _signInAttempt = 0;
  int _logoutAttempt = 0;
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
        state = me != null ? AuthPending(me) : AuthPending();
      } else if (api.kind == ApiErrorKind.notSignedIn ||
          api.code == ErrorCode.unauthenticated) {
        state = const AuthUnauthenticated(sessionEnded: true);
      } else {
        state = AuthBootstrapError(api);
      }
      return true;
    }
  }

  ApiError _asApiError(Object error) {
    if (error is ApiError) return error;
    if (error is PlatformException) {
      final code = error.code.toUpperCase();
      if (code == 'CANCELED') {
        return const ApiError(kind: ApiErrorKind.canceled, title: 'canceled');
      }
      if (code == 'OPEN_URL_FAILED') {
        return const ApiError(
          kind: ApiErrorKind.signIn,
          title: 'open_url_failed',
        );
      }
      return const ApiError(
        kind: ApiErrorKind.internal,
        title: 'platform_error',
      );
    }
    return const ApiError(kind: ApiErrorKind.internal, title: 'internal_error');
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
    final attempt = ++_signInAttempt;
    state = AuthSigningIn(desktop: !isMobilePlatform);
    String? desktopPending;
    String? mobilePending;
    try {
      if (isMobilePlatform) {
        final start = await bridge.startMobilePkce(config.callbackUri);
        if (attempt != _signInAttempt) {
          await _cancelMobile(start.pendingId);
          return;
        }
        mobilePending = start.pendingId;
        _pendingMobileId = start.pendingId;
        final callback = await bridge.openMobileAuth(
          start.authorizationUrl,
          config.callbackUri,
        );
        if (attempt != _signInAttempt) {
          await _cancelMobile(start.pendingId);
          return;
        }
        await bridge.completeMobilePkce(start.pendingId, callback);
        mobilePending = null;
        if (_pendingMobileId == start.pendingId) _pendingMobileId = null;
      } else {
        final start = await bridge.startDesktopPkce();
        if (attempt != _signInAttempt) {
          await _cancelDesktop(start.pendingId);
          return;
        }
        desktopPending = start.pendingId;
        _pendingDesktopId = start.pendingId;
        await bridge.openExternalUrl(start.authorizationUrl);
        if (attempt != _signInAttempt) {
          await _cancelDesktop(start.pendingId);
          if (_pendingDesktopId == start.pendingId) _pendingDesktopId = null;
          return;
        }
        await bridge.waitDesktopPkce(start.pendingId);
        if (_pendingDesktopId == start.pendingId) _pendingDesktopId = null;
        desktopPending = null;
      }
      if (attempt != _signInAttempt) return;
      await _loadProfile();
    } catch (error) {
      if (desktopPending != null) {
        await _cancelDesktop(desktopPending);
        if (_pendingDesktopId == desktopPending) _pendingDesktopId = null;
      }
      if (mobilePending != null) {
        await _cancelMobile(mobilePending);
        if (_pendingMobileId == mobilePending) _pendingMobileId = null;
      }
      if (attempt != _signInAttempt) return;
      final api = _asApiError(error);
      if (api.kind == ApiErrorKind.canceled ||
          api.kind == ApiErrorKind.timeout) {
        state = const AuthUnauthenticated();
      } else {
        state = AuthUnauthenticated(error: api);
      }
    }
  }

  Future<void> _cancelDesktop(String pendingId) async {
    try {
      await ref.read(bridgeProvider).cancelDesktopPkce(pendingId);
    } catch (_) {}
  }

  Future<void> _cancelMobile(String pendingId) async {
    try {
      await ref.read(bridgeProvider).cancelMobilePkce(pendingId);
    } catch (_) {}
  }

  Future<void> _cancelDesktopLogout(String pendingId) async {
    try {
      await ref.read(bridgeProvider).cancelDesktopLogout(pendingId);
    } catch (_) {}
  }

  Future<void> _cancelMobileLogout(String pendingId) async {
    try {
      await ref.read(bridgeProvider).cancelMobileLogout(pendingId);
    } catch (_) {}
  }

  Future<void> cancelSignIn() async {
    _signInAttempt++;
    final desktop = _pendingDesktopId;
    final mobile = _pendingMobileId;
    _pendingDesktopId = null;
    _pendingMobileId = null;
    if (desktop != null) await _cancelDesktop(desktop);
    if (mobile != null) await _cancelMobile(mobile);
    if (state is AuthSigningIn) {
      state = const AuthUnauthenticated();
    }
  }

  Future<void> signOut() async {
    final bridge = ref.read(bridgeProvider);
    final config = ref.read(appConfigProvider);
    final attempt = ++_logoutAttempt;
    state = const AuthSigningOut();
    BridgeSignOutResult result;
    try {
      result = await bridge.signOut(
        logoutRedirectUri: isMobilePlatform ? config.logoutUri : null,
      );
    } catch (error) {
      if (attempt != _logoutAttempt) return;
      state = AuthSignOutError(_asApiError(error));
      return;
    }
    _lastMe = null;
    if (attempt != _logoutAttempt) {
      await _cancelUnusedLogout(result);
      return;
    }
    final endUrl = result.endSessionUrl;
    final pending = result.logoutPendingId;
    if (endUrl != null && pending != null) {
      _pendingLogoutId = pending;
      _pendingLogoutMobile = isMobilePlatform;
      try {
        if (isMobilePlatform) {
          final callback = await bridge.openMobileAuth(
            endUrl,
            config.logoutUri,
          );
          if (attempt != _logoutAttempt) return;
          await bridge.completeMobileLogout(pending, callback);
        } else {
          await bridge.openExternalUrl(endUrl);
          if (attempt != _logoutAttempt) return;
          await bridge.waitDesktopLogout(pending);
        }
      } catch (_) {
        if (isMobilePlatform) {
          await _cancelMobileLogout(pending);
        } else {
          await _cancelDesktopLogout(pending);
        }
      } finally {
        if (_pendingLogoutId == pending) {
          _pendingLogoutId = null;
          _pendingLogoutMobile = false;
        }
      }
    }
    if (attempt != _logoutAttempt) return;
    state = const AuthUnauthenticated();
  }

  Future<void> _cancelUnusedLogout(BridgeSignOutResult result) async {
    final pending = result.logoutPendingId;
    if (pending == null) return;
    if (isMobilePlatform) {
      await _cancelMobileLogout(pending);
    } else {
      await _cancelDesktopLogout(pending);
    }
  }

  Future<void> cancelSignOut() async {
    _logoutAttempt++;
    final pending = _pendingLogoutId;
    final mobile = _pendingLogoutMobile;
    _pendingLogoutId = null;
    _pendingLogoutMobile = false;
    if (pending != null) {
      if (mobile) {
        await _cancelMobileLogout(pending);
      } else {
        await _cancelDesktopLogout(pending);
      }
    }
    if (state is AuthSigningOut) {
      state = const AuthUnauthenticated();
    }
  }

  Future<void> retrySignOut() async {
    await signOut();
  }

  Future<ApiError?> changeServer(String raw) async {
    final bridge = ref.read(bridgeProvider);
    final String canonical;
    final BridgeAuthConfig discovered;
    try {
      canonical = await bridge.validateServerUrl(raw);
      discovered = await bridge.discoverAuthConfig(canonical);
    } catch (error) {
      return _asApiError(error);
    }
    try {
      await bridge.signOutLocal();
    } catch (error) {
      return _asApiError(error);
    }
    final config = ref.read(appConfigProvider);
    try {
      await ref
          .read(preferencesProvider)
          .setString(config.prefKey('server_url'), canonical);
      _serverUrl = canonical;
      _authConfig = discovered;
      await bridge.openSession(config, canonical);
      _lastMe = null;
      state = const AuthUnauthenticated();
      return null;
    } catch (error) {
      final api = _asApiError(error);
      state = AuthBootstrapError(api);
      return api;
    }
  }

  Future<({bool stillPending, ApiError? error})> refreshMe() async {
    try {
      final me = await ref.read(bridgeProvider).me();
      _lastMe = me;
      switch (me.user.status) {
        case UserStatus.disabled:
          state = const AuthDisabled();
          return (stillPending: false, error: null);
        case UserStatus.pending:
          state = AuthPending(me);
          return (stillPending: true, error: null);
        default:
          state = AuthAuthenticated(me);
          return (stillPending: false, error: null);
      }
    } catch (error) {
      return (stillPending: false, error: handleError(error));
    }
  }

  /// The one entry point for bridge errors of calls made while signed in. Returns the error when
  /// the screen that made the call should show it.
  ApiError? handleError(Object error) {
    final api = _asApiError(error);
    if (api.kind == ApiErrorKind.notSignedIn ||
        api.code == ErrorCode.unauthenticated) {
      _lastMe = null;
      state = const AuthUnauthenticated(sessionEnded: true);
      return null;
    }
    if (api.code == ErrorCode.accountDisabled) {
      state = AuthDisabled(error: api);
      return null;
    }
    if (api.code == ErrorCode.accountPending) {
      final me = _lastMe;
      state = me != null ? AuthPending(me) : AuthPending();
      return null;
    }
    return api;
  }
}
