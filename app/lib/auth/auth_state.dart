import '../bridge/api/types.dart';
import '../bridge/error.dart';

sealed class AuthState {
  const AuthState();
}

final class AuthBootstrapping extends AuthState {
  const AuthBootstrapping();
}

final class AuthBootstrapError extends AuthState {
  const AuthBootstrapError(this.error);
  final ApiError error;
}

final class AuthUnauthenticated extends AuthState {
  const AuthUnauthenticated({
    this.error,
    this.sessionEnded = false,
    this.inviteDropped = false,
  });
  final ApiError? error;
  final bool sessionEnded;
  final bool inviteDropped;
}

final class AuthSigningIn extends AuthState {
  const AuthSigningIn({this.canCancel = false});

  /// Whether the browser part is still open. Once the credentials are with the bridge, a cancel
  /// could not stop them from being saved.
  final bool canCancel;
}

final class AuthLoadingProfile extends AuthState {
  const AuthLoadingProfile();
}

final class AuthAuthenticated extends AuthState {
  const AuthAuthenticated(this.me);
  final BridgeMe me;
}

final class AuthPending extends AuthState {
  const AuthPending([this.me]);
  final BridgeMe? me;
}

final class AuthDisabled extends AuthState {
  const AuthDisabled({this.error});
  final ApiError? error;
}

final class AuthSigningOut extends AuthState {
  const AuthSigningOut({this.canCancel = false});

  /// Whether only the identity provider's page is left; the local session is already cleared.
  final bool canCancel;
}

final class AuthSignOutError extends AuthState {
  const AuthSignOutError(this.error);
  final ApiError error;
}
