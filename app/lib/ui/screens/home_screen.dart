import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../auth/auth_state.dart';
import '../../bridge/api/types.dart';
import '../../l10n/l10n.dart';
import '../../utils/format.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_link.dart';
import '../widgets/page_header.dart';
import '../widgets/section_panel.dart';
import '../widgets/user_status_badge.dart';

String authModeLabel(AuthMode mode) => switch (mode) {
  AuthMode.oidc => 'oidc',
  AuthMode.apiKey => 'api_key',
  AuthMode.unknown => 'unknown',
};

class HomeScreen extends ConsumerWidget {
  const HomeScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final state = ref.watch(authControllerProvider);
    if (state is! AuthAuthenticated) return const SizedBox.shrink();
    final me = state.me;
    final mode =
        ref.read(authControllerProvider.notifier).authConfig?.mode ??
        AuthMode.unknown;
    final isOidc = mode == AuthMode.oidc;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        AxonPageHeader(title: l10n.homeTitle, description: l10n.homeBody),
        const SizedBox(height: AxonSpacing.space6),
        AxonSurfacePanel(
          child: AxonKeyValueList(
            rows: [
              (
                label: l10n.homeName,
                value: Text(
                  me.user.displayName,
                  style: AxonTypography.body.copyWith(color: tokens.ink),
                ),
              ),
              (
                label: l10n.homeEmail,
                value: Text(
                  isOidc ? (me.user.email ?? '—') : l10n.homeLocalKey,
                  style: AxonTypography.body.copyWith(color: tokens.ink),
                ),
              ),
              (
                label: l10n.homeRole,
                value: Text(
                  userRoleLabel(l10n, me.user.role),
                  style: AxonTypography.labelMono.copyWith(color: tokens.ink),
                ),
              ),
              (
                label: l10n.homeStatus,
                value: UserStatusBadge(status: me.user.status),
              ),
              (
                label: l10n.homeAuthMode,
                value: Text(
                  authModeLabel(mode),
                  style: AxonTypography.labelMono.copyWith(color: tokens.ink),
                ),
              ),
              (
                label: l10n.homeTeams,
                value: AxonLink(
                  label: '${me.teams.length}',
                  style: tabularNumbers(AxonTypography.metric)
                      .copyWith(color: tokens.ink),
                  icon: LucideIcons.chevronRight,
                  underline: false,
                  onTap: () => context.go('/teams'),
                ),
              ),
            ],
          ),
        ),
        const SizedBox(height: AxonSpacing.space6),
        Text(
          l10n.homeNextSteps.toUpperCase(),
          style: AxonTypography.eyebrow.copyWith(color: tokens.inkMuted),
        ),
        const SizedBox(height: AxonSpacing.space2),
        Container(
          decoration: BoxDecoration(
            border: Border(
              top: BorderSide(color: tokens.line, width: AxonLayout.hairline),
              bottom: BorderSide(
                color: tokens.line,
                width: AxonLayout.hairline,
              ),
            ),
          ),
          child: Column(
            children: [
              AxonLink(
                label: l10n.homeCreateToken,
                style: AxonTypography.bodyStrong.copyWith(color: tokens.ink),
                icon: LucideIcons.chevronRight,
                underline: false,
                expand: true,
                onTap: () => context.go('/tokens'),
              ),
              Divider(color: tokens.line, height: 1),
              AxonLink(
                label: l10n.homeCreateTeam,
                style: AxonTypography.bodyStrong.copyWith(color: tokens.ink),
                icon: LucideIcons.chevronRight,
                underline: false,
                expand: true,
                onTap: () => context.go('/teams'),
              ),
            ],
          ),
        ),
      ],
    );
  }
}
