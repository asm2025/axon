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
  const AuthUnauthenticated({this.error, this.sessionEnded = false});
  final ApiError? error;
  final bool sessionEnded;
}

final class AuthSigningIn extends AuthState {
  const AuthSigningIn({this.desktop = false});
  final bool desktop;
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
  const AuthSigningOut();
}

final class AuthSignOutError extends AuthState {
  const AuthSignOutError(this.error);
  final ApiError error;
}
