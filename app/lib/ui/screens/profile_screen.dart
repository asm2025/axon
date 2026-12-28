import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../auth/auth_state.dart';
import '../../bridge/api/types.dart';
import '../../bridge/error.dart';
import '../../l10n/l10n.dart';
import '../../services/axon_bridge.dart';
import '../../utils/format.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_button.dart';
import '../widgets/axon_dialog.dart';
import '../widgets/axon_link.dart';
import '../widgets/confirm_dialog.dart';
import '../widgets/page_header.dart';
import '../widgets/problem_alert.dart';
import '../widgets/section_panel.dart';
import '../widgets/user_status_badge.dart';

class ProfileScreen extends ConsumerStatefulWidget {
  const ProfileScreen({super.key});

  @override
  ConsumerState<ProfileScreen> createState() => _ProfileScreenState();
}

class _ProfileScreenState extends ConsumerState<ProfileScreen> {
  ApiError? _externalProblem;

  Future<void> _openAccount(String url) async {
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    if (_externalProblem != null) {
      setState(() => _externalProblem = null);
    }
    try {
      await ref.read(bridgeProvider).openExternalUrl(url);
    } catch (error) {
      if (!mounted || !controller.isCurrentSession(gen)) return;
      final api = controller.handleError(error);
      if (api != null && mounted) setState(() => _externalProblem = api);
    }
  }

  Future<ApiError?> _deleteAccount(BridgeMe me) async {
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    try {
      await ref.read(bridgeProvider).deleteMe(me.user.displayName);
      if (!mounted || !controller.isCurrentSession(gen)) return null;
      unawaited(controller.signOut());
      return null;
    } catch (error) {
      if (!mounted || !controller.isCurrentSession(gen)) return null;
      return controller.handleError(error);
    }
  }

  Widget _soleTeamOwnerExtra(ApiError error, BridgeMe me) {
    if (error.code != ErrorCode.soleTeamOwner) return const SizedBox.shrink();
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final teams = error.teams ?? const <String>[];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          l10n.profileSoleTeamOwnerGuidance,
          style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
        ),
        if (teams.isNotEmpty) ...[
          const SizedBox(height: AxonSpacing.space2),
          for (final teamId in teams)
            Builder(
              builder: (dialogContext) {
                BridgeTeamMembership? known;
                for (final membership in me.teams) {
                  if (membership.team.id == teamId) {
                    known = membership;
                    break;
                  }
                }
                if (known == null) {
                  return Padding(
                    padding: const EdgeInsets.symmetric(vertical: 2),
                    child: Text(
                      teamId,
                      style: AxonTypography.labelMono.copyWith(
                        color: tokens.inkMuted,
                      ),
                    ),
                  );
                }
                return AxonLink(
                  label: known.team.name,
                  onTap: () {
                    Navigator.of(dialogContext).pop();
                    if (mounted) context.go('/teams/${known!.team.id}');
                  },
                );
              },
            ),
        ],
      ],
    );
  }

  Future<void> _confirmDelete(BridgeMe me) async {
    await showAxonDialog<bool>(
      context: context,
      builder: (_) => AxonConfirmDialog(
        title: context.l10n.profileDeleteTitle,
        description: context.l10n.profileDeleteDescription,
        confirmLabel: context.l10n.profileDeleteAccount,
        pendingLabel: context.l10n.profileDeleting,
        confirmValue: me.user.displayName,
        confirmInputLabel: context.l10n.profileDeleteInputLabel,
        confirmInputPlaceholder: me.user.displayName,
        onConfirm: () => _deleteAccount(me),
        errorExtraBuilder: (error) => _soleTeamOwnerExtra(error, me),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final state = ref.watch(authControllerProvider);
    if (state is! AuthAuthenticated) return const SizedBox.shrink();
    final me = state.me;
    final controller = ref.read(authControllerProvider.notifier);
    final mode = controller.authConfig?.mode ?? AuthMode.unknown;
    final isOidc = mode == AuthMode.oidc;
    final accountUrl = isOidc && isSafeHttpUrl(me.accountUrl)
        ? me.accountUrl
        : null;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        AxonPageHeader(title: l10n.profileTitle),
        const SizedBox(height: AxonSpacing.space6),
        if (isOidc) ...[
          Text(
            l10n.profileIdentityTitle.toUpperCase(),
            style: AxonTypography.eyebrow.copyWith(color: tokens.inkMuted),
          ),
          const SizedBox(height: AxonSpacing.space2),
          AxonSurfacePanel(
            child: AxonKeyValueList(
              rows: [
                (
                  label: l10n.profileName,
                  value: Text(
                    me.user.displayName,
                    style: AxonTypography.body.copyWith(color: tokens.ink),
                  ),
                ),
                (
                  label: l10n.profileEmail,
                  value: Column(
                    crossAxisAlignment: CrossAxisAlignment.end,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        me.user.email ?? '—',
                        style: AxonTypography.body.copyWith(color: tokens.ink),
                        textAlign: TextAlign.right,
                      ),
                      Text(
                        me.user.emailVerified
                            ? l10n.profileEmailVerified
                            : l10n.profileEmailUnverified,
                        style: AxonTypography.caption.copyWith(
                          color: tokens.inkMuted,
                        ),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
          if (accountUrl != null) ...[
            const SizedBox(height: AxonSpacing.space3),
            AxonLink(
              label: l10n.profileManageAccount,
              icon: LucideIcons.externalLink,
              onTap: () => _openAccount(accountUrl),
            ),
          ],
          if (_externalProblem != null) ...[
            const SizedBox(height: AxonSpacing.space3),
            ProblemAlert.fromApi(l10n, _externalProblem!),
          ],
        ] else ...[
          AxonSurfacePanel(
            padding: const EdgeInsets.all(AxonSpacing.space4),
            child: Text(
              l10n.profileApiKeyBody,
              style: AxonTypography.body.copyWith(color: tokens.ink),
            ),
          ),
        ],
        const SizedBox(height: AxonSpacing.space6),
        Text(
          l10n.profileAccountTitle.toUpperCase(),
          style: AxonTypography.eyebrow.copyWith(color: tokens.inkMuted),
        ),
        const SizedBox(height: AxonSpacing.space2),
        AxonSurfacePanel(
          child: AxonKeyValueList(
            rows: [
              (
                label: l10n.profileRole,
                value: Text(
                  userRoleLabel(l10n, me.user.role),
                  style: AxonTypography.labelMono.copyWith(color: tokens.ink),
                ),
              ),
              (
                label: l10n.profileStatus,
                value: UserStatusBadge(status: me.user.status),
              ),
              (
                label: l10n.profileMemberSince,
                value: Text(
                  formatDate(me.user.createdAt),
                  style: tabularNumbers(AxonTypography.metric)
                      .copyWith(color: tokens.ink),
                ),
              ),
              (
                label: l10n.profileTeams,
                value: me.teams.isEmpty
                    ? Text(
                        l10n.profileTeamsEmpty,
                        style: AxonTypography.caption.copyWith(
                          color: tokens.inkMuted,
                        ),
                      )
                    : Column(
                        crossAxisAlignment: CrossAxisAlignment.end,
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          for (final membership in me.teams)
                            Padding(
                              padding: const EdgeInsets.symmetric(vertical: 2),
                              child: Wrap(
                                crossAxisAlignment: WrapCrossAlignment.center,
                                alignment: WrapAlignment.end,
                                spacing: AxonSpacing.space2,
                                children: [
                                  AxonLink(
                                    label: membership.team.name,
                                    onTap: () => context.go(
                                      '/teams/${membership.team.id}',
                                    ),
                                  ),
                                  Text(
                                    teamRoleLabel(l10n, membership.role),
                                    style: AxonTypography.labelMono.copyWith(
                                      color: tokens.inkMuted,
                                    ),
                                  ),
                                ],
                              ),
                            ),
                        ],
                      ),
              ),
            ],
          ),
        ),
        const SizedBox(height: AxonSpacing.space6),
        AxonButton(
          label: l10n.authSignOut,
          variant: AxonButtonVariant.secondary,
          onPressed: () => controller.signOut(),
        ),
        if (isOidc) ...[
          const SizedBox(height: AxonSpacing.space6),
          Text(
            l10n.profileDangerTitle.toUpperCase(),
            style: AxonTypography.eyebrow.copyWith(color: tokens.inkMuted),
          ),
          const SizedBox(height: AxonSpacing.space2),
          Text(
            l10n.profileDeleteBody,
            style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
          ),
          const SizedBox(height: AxonSpacing.space3),
          AxonButton(
            label: l10n.profileDeleteAccount,
            variant: AxonButtonVariant.danger,
            onPressed: () => _confirmDelete(me),
          ),
        ],
      ],
    );
  }
}
