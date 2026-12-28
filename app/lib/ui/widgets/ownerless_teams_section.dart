import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../bridge/api/types.dart';
import '../../bridge/error.dart';
import '../../l10n/l10n.dart';
import '../../providers/admin_users_provider.dart';
import '../../services/axon_bridge.dart';
import '../../utils/format.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import 'axon_button.dart';
import 'axon_dialog.dart';
import 'confirm_dialog.dart';
import 'pagination.dart';
import 'problem_alert.dart';
import 'section_panel.dart';
import 'status_badge.dart';

class OwnerlessTeamsSection extends ConsumerStatefulWidget {
  const OwnerlessTeamsSection({super.key});

  @override
  ConsumerState<OwnerlessTeamsSection> createState() =>
      _OwnerlessTeamsSectionState();
}

class _OwnerlessTeamsSectionState extends ConsumerState<OwnerlessTeamsSection> {
  int _page = 1;
  String? _makeOwnerPending;
  ApiError? _pageProblem;

  Future<({ApiError? error, bool ok})> _guarded(
    Future<void> Function() call,
  ) async {
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    try {
      await call();
      if (!mounted || !controller.isCurrentSession(gen)) {
        return (error: null, ok: false);
      }
      return (error: null, ok: true);
    } catch (error) {
      if (!mounted || !controller.isCurrentSession(gen)) {
        return (error: null, ok: false);
      }
      return (error: controller.handleError(error), ok: false);
    }
  }

  Future<bool> _confirm({
    required String title,
    required String description,
    required String confirmLabel,
    required String pendingLabel,
    String? confirmValue,
    String? confirmInputLabel,
    required Future<({ApiError? error, bool ok})> Function() run,
  }) async {
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    ({ApiError? error, bool ok})? outcome;
    final result = await showAxonDialog<bool>(
      context: context,
      builder: (_) => AxonConfirmDialog(
        title: title,
        description: description,
        confirmLabel: confirmLabel,
        pendingLabel: pendingLabel,
        confirmValue: confirmValue,
        confirmInputLabel: confirmInputLabel,
        confirmInputPlaceholder: confirmValue,
        onConfirm: () async {
          final value = await run();
          outcome = value;
          return value.error;
        },
      ),
    );
    return result == true &&
        (outcome?.ok ?? false) &&
        mounted &&
        controller.isCurrentSession(gen);
  }

  void _afterChange() {
    invalidateAdminUsers(ref, includeDetails: false);
    unawaited(ref.read(authControllerProvider.notifier).refreshMe());
  }

  Future<void> _makeOwner(
    BridgeOwnerlessTeam team,
    BridgeOwnerlessTeamMember member,
  ) async {
    final key = '${team.team.id}:${member.userId}';
    setState(() {
      _makeOwnerPending = key;
      _pageProblem = null;
    });
    final result = await _guarded(
      () => ref.read(bridgeProvider).makeTeamOwner(team.team.id, member.userId),
    );
    if (!mounted) return;
    setState(() {
      _makeOwnerPending = null;
      _pageProblem = result.error;
    });
    if (result.ok) _afterChange();
  }

  Future<void> _removeOwner(
    BridgeOwnerlessTeam team,
    BridgeOwnerlessTeamMember member,
  ) async {
    final l10n = context.l10n;
    final done = await _confirm(
      title: l10n.adminUsersRemoveOwnerTitle,
      description: l10n.adminUsersRemoveOwnerDescription(
        member.displayName,
        team.team.name,
      ),
      confirmLabel: l10n.adminUsersRemoveOwner,
      pendingLabel: l10n.commonSaving,
      run: () => _guarded(
        () => ref
            .read(bridgeProvider)
            .removeTeamOwner(team.team.id, member.userId),
      ),
    );
    if (done && mounted) _afterChange();
  }

  Future<void> _deleteTeam(BridgeOwnerlessTeam team) async {
    final l10n = context.l10n;
    final done = await _confirm(
      title: l10n.adminUsersDeleteTeamTitle,
      description: l10n.adminUsersDeleteTeamDescription(team.team.name),
      confirmLabel: l10n.adminUsersDeleteTeam,
      pendingLabel: l10n.adminUsersDeleting,
      confirmValue: team.team.name,
      confirmInputLabel: l10n.adminUsersTeamName,
      run: () => _guarded(
        () => ref
            .read(bridgeProvider)
            .deleteOwnerlessTeam(team.team.id, team.team.name),
      ),
    );
    if (done && mounted) _afterChange();
  }

  Widget _teamItem(BuildContext context, BridgeOwnerlessTeam item, bool phone) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final hasOwner = item.members.any((m) => m.role == TeamRole.owner);
    final horizontal = phone ? 0.0 : AxonSpacing.space4;
    return Padding(
      padding: EdgeInsets.symmetric(
        horizontal: horizontal,
        vertical: AxonSpacing.space4,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Text(
                      item.team.name,
                      style: AxonTypography.heading3.copyWith(
                        color: tokens.ink,
                      ),
                    ),
                    const SizedBox(height: AxonSpacing.space1),
                    Text(
                      item.team.id,
                      style: AxonTypography.labelMono.copyWith(
                        color: tokens.inkMuted,
                      ),
                    ),
                  ],
                ),
              ),
              if (!hasOwner) ...[
                const SizedBox(width: AxonSpacing.space2),
                AxonStatusBadge(
                  status: AxonStatus.warn,
                  label: l10n.adminUsersNoOwner,
                ),
              ],
            ],
          ),
          if (item.members.isNotEmpty) ...[
            const SizedBox(height: AxonSpacing.space3),
            Container(
              decoration: BoxDecoration(
                border: Border.symmetric(
                  horizontal: BorderSide(
                    color: tokens.line,
                    width: AxonLayout.hairline,
                  ),
                ),
              ),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  for (var i = 0; i < item.members.length; i++) ...[
                    _memberRow(
                      context,
                      item,
                      item.members[i],
                      hasDivider: i > 0,
                    ),
                  ],
                ],
              ),
            ),
          ],
          const SizedBox(height: AxonSpacing.space3),
          if (item.canDelete)
            AxonButton(
              key: ValueKey('ownerless-delete-${item.team.id}'),
              label: l10n.adminUsersDeleteTeam,
              variant: AxonButtonVariant.danger,
              onPressed: () => _deleteTeam(item),
            )
          else
            Text(
              l10n.adminUsersLocalUserOwns,
              style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
            ),
        ],
      ),
    );
  }

  Widget _memberRow(
    BuildContext context,
    BridgeOwnerlessTeam team,
    BridgeOwnerlessTeamMember member, {
    required bool hasDivider,
  }) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final key = '${team.team.id}:${member.userId}';
    final pendingThis = _makeOwnerPending == key;
    final row = Padding(
      padding: const EdgeInsets.symmetric(vertical: AxonSpacing.space2),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  member.displayName,
                  style: AxonTypography.body.copyWith(color: tokens.ink),
                ),
                Text(
                  member.email ?? '—',
                  style: AxonTypography.caption.copyWith(
                    color: tokens.inkMuted,
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(width: AxonSpacing.space2),
          Column(
            crossAxisAlignment: CrossAxisAlignment.end,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                teamRoleLabel(l10n, member.role),
                style: AxonTypography.labelMono.copyWith(
                  color: tokens.inkMuted,
                ),
              ),
              const SizedBox(height: AxonSpacing.space1),
              if (member.role == TeamRole.owner)
                AxonButton(
                  key: ValueKey(
                    'ownerless-remove-owner-${team.team.id}-${member.userId}',
                  ),
                  label: l10n.adminUsersRemoveOwner,
                  variant: AxonButtonVariant.secondary,
                  small: true,
                  onPressed: () => _removeOwner(team, member),
                )
              else
                AxonButton(
                  key: ValueKey(
                    'ownerless-make-owner-${team.team.id}-${member.userId}',
                  ),
                  label: pendingThis
                      ? l10n.commonSaving
                      : l10n.adminUsersMakeOwner,
                  variant: AxonButtonVariant.secondary,
                  small: true,
                  onPressed: pendingThis
                      ? null
                      : () => _makeOwner(team, member),
                ),
            ],
          ),
        ],
      ),
    );
    if (!hasDivider) return row;
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        Divider(color: tokens.line, height: 1),
        row,
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final async = ref.watch(adminOwnerlessTeamsProvider(_page));
    if (async.isLoading) return const SizedBox.shrink();
    if (async.hasError) {
      final error = async.error;
      return Padding(
        padding: const EdgeInsets.only(bottom: AxonSpacing.space6),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            if (error is ApiError)
              ProblemAlert.fromApi(l10n, error)
            else
              ProblemAlert(l10n: l10n),
            const SizedBox(height: AxonSpacing.space3),
            AxonButton(
              label: l10n.commonRetry,
              variant: AxonButtonVariant.secondary,
              onPressed: () =>
                  ref.invalidate(adminOwnerlessTeamsProvider(_page)),
            ),
          ],
        ),
      );
    }
    final data = async.requireValue;
    if (data.total == BigInt.zero) return const SizedBox.shrink();
    final phone = MediaQuery.sizeOf(context).width < 600;
    final pageSize = data.pageSize.toInt() > 0 ? data.pageSize.toInt() : 20;
    return Padding(
      padding: const EdgeInsets.only(bottom: AxonSpacing.space6),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            l10n.adminUsersOwnerlessTitle.toUpperCase(),
            style: AxonTypography.eyebrow.copyWith(color: tokens.inkMuted),
          ),
          const SizedBox(height: AxonSpacing.space2),
          if (_pageProblem != null) ...[
            ProblemAlert.fromApi(l10n, _pageProblem!),
            const SizedBox(height: AxonSpacing.space3),
          ],
          AxonSurfacePanel(
            child: Column(
              key: const ValueKey('ownerless-teams'),
              mainAxisSize: MainAxisSize.min,
              children: [
                for (var i = 0; i < data.items.length; i++) ...[
                  _teamItem(context, data.items[i], phone),
                  if (i < data.items.length - 1)
                    Divider(color: tokens.line, height: 1),
                ],
              ],
            ),
          ),
          const SizedBox(height: AxonSpacing.space3),
          AxonPagination(
            page: data.page.toInt(),
            pageSize: pageSize,
            total: data.total.toInt(),
            onPageChange: (next) => setState(() => _page = next),
          ),
        ],
      ),
    );
  }
}
