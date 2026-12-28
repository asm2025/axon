import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../auth/auth_controller.dart';
import '../auth/auth_state.dart';
import '../auth/pending_invite.dart';
import '../bridge/api/types.dart';
import '../services/preferences.dart';
import '../utils/invite.dart';
import '../ui/screens/bootstrap_screens.dart';
import '../ui/screens/disabled_screen.dart';
import '../ui/screens/home_screen.dart';
import '../ui/screens/invite_screen.dart';
import '../ui/screens/not_found_screen.dart';
import '../ui/screens/pending_screen.dart';
import '../ui/screens/profile_screen.dart';
import '../ui/screens/sign_in_screen.dart';
import '../ui/screens/team_detail_screen.dart';
import '../ui/screens/teams_screen.dart';
import '../ui/screens/users_screen.dart';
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
      final config = ref.read(appConfigProvider);
      final pendingInvite = ref.read(pendingInviteProvider);
      final location = state.uri.path;
      final hasScheme = state.uri.scheme.isNotEmpty;
      final inviteCode = extractDeepLinkInviteCode(
        state.uri,
        expectedScheme: config.urlScheme,
      );
      final onInvitePath =
          location == '/invite' || location.startsWith('/invite/');
      String takePendingOr(String fallback) {
        if (!pendingInvite.isHeld) return fallback;
        final code = pendingInvite.take();
        if (code == null || code.isEmpty) return fallback;
        return '/invite/${Uri.encodeComponent(code)}';
      }

      switch (auth) {
        case AuthBootstrapping():
        case AuthLoadingProfile():
          if (inviteCode != null) pendingInvite.set(inviteCode);
          return location == '/loading' ? null : '/loading';
        case AuthBootstrapError():
        case AuthSignOutError():
          if (inviteCode != null) pendingInvite.set(inviteCode);
          return location == '/error' ? null : '/error';
        case AuthUnauthenticated():
        case AuthSigningIn():
        case AuthSigningOut():
          if (inviteCode != null) pendingInvite.set(inviteCode);
          return location == '/sign-in' ? null : '/sign-in';
        case AuthPending():
          if (hasScheme && inviteCode != null) {
            pendingInvite.clear();
            return '/invite/${Uri.encodeComponent(inviteCode)}';
          }
          if (onInvitePath) return null;
          if (pendingInvite.isHeld) return takePendingOr('/pending');
          return location == '/pending' ? null : '/pending';
        case AuthDisabled():
          pendingInvite.clear();
          return location == '/disabled' ? null : '/disabled';
        case AuthAuthenticated(me: final me):
          if (hasScheme && inviteCode != null) {
            pendingInvite.clear();
            return '/invite/${Uri.encodeComponent(inviteCode)}';
          }
          if (onInvitePath) return null;
          if (pendingInvite.isHeld) return takePendingOr('/');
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
        builder: (context, state) =>
            PendingScreen(joinedTeam: state.uri.queryParameters['joined']),
      ),
      GoRoute(
        path: '/disabled',
        builder: (context, state) => const DisabledScreen(),
      ),
      GoRoute(
        path: '/invite',
        builder: (context, state) => const InviteScreen(),
      ),
      GoRoute(
        path: '/invite/:code',
        builder: (context, state) =>
            InviteScreen(code: state.pathParameters['code']),
      ),
      ShellRoute(
        builder: (context, state, child) =>
            AppShell(location: state.uri.path, child: child),
        routes: [
          GoRoute(
            path: '/',
            builder: (context, state) => const ShellPage(child: HomeScreen()),
          ),
          GoRoute(
            path: '/profile',
            builder: (context, state) =>
                const ShellPage(child: ProfileScreen()),
          ),
          GoRoute(
            path: '/tokens',
            builder: (context, state) => const ShellPage(child: TokensScreen()),
          ),
          GoRoute(
            path: '/teams',
            builder: (context, state) => const ShellPage(child: TeamsScreen()),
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
            builder: (context, state) => const ShellPage(child: UsersScreen()),
          ),
        ],
      ),
    ],
    errorBuilder: (context, state) => const NotFoundScreen(),
  );
  ref.onDispose(() {
    router.dispose();
    refresh.dispose();
  });
  return router;
});
