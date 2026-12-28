import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../auth/auth_controller.dart';
import '../auth/auth_state.dart';
import '../bridge/api/types.dart';
import '../ui/screens/bootstrap_screens.dart';
import '../ui/screens/disabled_screen.dart';
import '../ui/screens/home_screen.dart';
import '../ui/screens/pending_screen.dart';
import '../ui/screens/placeholders.dart';
import '../ui/screens/profile_screen.dart';
import '../ui/screens/sign_in_screen.dart';
import '../ui/screens/team_detail_screen.dart';
import '../ui/screens/teams_screen.dart';
import '../ui/screens/tokens_screen.dart';
import '../ui/shell/app_shell.dart';
import '../ui/shell/shell_page.dart';

class _AuthRefresh extends ChangeNotifier {
  void notify() => notifyListeners();
}

final routerProvider = Provider<GoRouter>((ref) {
  final refresh = _AuthRefresh();
  ref.listen(authControllerProvider, (_, _) => refresh.notify());
  final router = GoRouter(
    initialLocation: '/loading',
    refreshListenable: refresh,
    redirect: (context, state) {
      final auth = ref.read(authControllerProvider);
      final location = state.uri.path;
      switch (auth) {
        case AuthBootstrapping():
        case AuthLoadingProfile():
          return location == '/loading' ? null : '/loading';
        case AuthBootstrapError():
        case AuthSignOutError():
          return location == '/error' ? null : '/error';
        case AuthUnauthenticated():
        case AuthSigningIn():
        case AuthSigningOut():
          return location == '/sign-in' ? null : '/sign-in';
        case AuthPending():
          return location == '/pending' ? null : '/pending';
        case AuthDisabled():
          return location == '/disabled' ? null : '/disabled';
        case AuthAuthenticated(me: final me):
          const authRoutes = {
            '/sign-in',
            '/loading',
            '/error',
            '/pending',
            '/disabled',
          };
          if (authRoutes.contains(location)) {
            return '/';
          }
          if (location == '/admin/users' && me.user.role != UserRole.admin) {
            return '/';
          }
          return null;
      }
    },
    routes: [
      GoRoute(
        path: '/loading',
        builder: (context, state) => const BootstrapLoadingScreen(),
      ),
      GoRoute(
        path: '/error',
        builder: (context, state) => const BootstrapErrorScreen(),
      ),
      GoRoute(
        path: '/sign-in',
        builder: (context, state) => const SignInScreen(),
      ),
      GoRoute(
        path: '/pending',
        builder: (context, state) => const PendingScreen(),
      ),
      GoRoute(
        path: '/disabled',
        builder: (context, state) => const DisabledScreen(),
      ),
      ShellRoute(
        builder: (context, state, child) =>
            AppShell(location: state.uri.path, child: child),
        routes: [
          GoRoute(
            path: '/',
            builder: (context, state) =>
                const ShellPage(child: HomeScreen()),
          ),
          GoRoute(
            path: '/profile',
            builder: (context, state) =>
                const ShellPage(child: ProfileScreen()),
          ),
          GoRoute(
            path: '/tokens',
            builder: (context, state) =>
                const ShellPage(child: TokensScreen()),
          ),
          GoRoute(
            path: '/teams',
            builder: (context, state) =>
                const ShellPage(child: TeamsScreen()),
          ),
          GoRoute(
            path: '/teams/:teamId',
            builder: (context, state) => ShellPage(
              child: TeamDetailScreen(
                teamId: state.pathParameters['teamId'] ?? '',
              ),
            ),
          ),
          GoRoute(
            path: '/admin/users',
            builder: (context, state) =>
                const ShellPage(child: UsersPlaceholder()),
          ),
        ],
      ),
    ],
    errorBuilder: (context, state) => const NotFoundPlaceholder(),
  );
  ref.onDispose(() {
    router.dispose();
    refresh.dispose();
  });
  return router;
});
