import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../auth/auth_state.dart';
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
import 'problem_alert.dart';
import 'section_panel.dart';
import 'user_status_badge.dart';

Future<void> showUserDetailDialog(
  BuildContext context,
  WidgetRef ref,
  String userId,
) {
  return showAxonDialog<void>(
    context: context,
    builder: (_) => UserDetailDialog(userId: userId),
  );
}

class UserDetailDialog extends ConsumerStatefulWidget {
  const UserDetailDialog({super.key, required this.userId});

  final String userId;

  @override
  ConsumerState<UserDetailDialog> createState() => _UserDetailDialogState();
}

class _UserDetailDialogState extends ConsumerState<UserDetailDialog> {
  final Set<String> _requestedInviterIds = {};
  final Map<String, String> _inviterNames = {};
  String? _actionPending;
  ApiError? _actionError;

  String? get _selfId {
    final state = ref.read(authControllerProvider);
    return state is AuthAuthenticated ? state.me.user.id : null;
  }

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
    required Future<({ApiError? error, bool ok})> Function() run,
    Widget Function(ApiError error)? errorExtraBuilder,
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
        onConfirm: () async {
          final value = await run();
          outcome = value;
          return value.error;
        },
        errorExtraBuilder: errorExtraBuilder,
      ),
    );
    return result == true &&
        (outcome?.ok ?? false) &&
        mounted &&
        controller.isCurrentSession(gen);
  }

  Future<void> _afterUserChange(String userId, {required bool deleted}) async {
    final self = userId == _selfId;
    if (deleted) {
      invalidateAdminUsers(ref, includeDetails: false);
      if (mounted) Navigator.of(context).pop();
      return;
    }
    invalidateAdminUsers(ref);
    if (self) {
      if (mounted) Navigator.of(context).pop();
      unawaited(ref.read(authControllerProvider.notifier).refreshMe());
    }
  }

  Future<void> _loadInviter(String id) async {
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    try {
      final detail = await ref.read(bridgeProvider).user(id);
      if (!mounted || !controller.isCurrentSession(gen)) return;
      setState(() => _inviterNames[id] = detail.user.displayName);
    } catch (error) {
      if (!mounted || !controller.isCurrentSession(gen)) return;
      final notFound =
          error is ApiError &&
          (error.code == ErrorCode.notFound || error.status == 404);
      if (notFound) {
        setState(() {
          _inviterNames[id] = context.l10n.adminUsersUnknownInviter;
        });
        return;
      }
      final api = controller.handleError(error);
      if (!mounted || !controller.isCurrentSession(gen) || api == null) return;
      setState(() {
        _inviterNames[id] = context.l10n.adminUsersInviterUnavailable;
      });
    }
  }

  Future<void> _changeStatus(
    BridgeUser user,
    UserStatus status,
    String pendingKey,
  ) async {
    setState(() {
      _actionPending = pendingKey;
      _actionError = null;
    });
    final result = await _guarded(
      () => ref.read(bridgeProvider).updateUser(user.id, status: status),
    );
    if (!mounted) return;
    setState(() {
      _actionPending = null;
      _actionError = result.error;
    });
    if (result.ok) await _afterUserChange(user.id, deleted: false);
  }

  Future<void> _confirmDisable(BridgeUser user) async {
    final l10n = context.l10n;
    final done = await _confirm(
      title: l10n.adminUsersDisableTitle,
      description: l10n.adminUsersDisableDescription(user.displayName),
      confirmLabel: l10n.adminUsersDisable,
      pendingLabel: l10n.adminUsersDisabling,
      run: () => _guarded(
        () => ref
            .read(bridgeProvider)
            .updateUser(user.id, status: UserStatus.disabled),
      ),
    );
    if (done && mounted) await _afterUserChange(user.id, deleted: false);
  }

  Future<void> _changeRole(BridgeUser user, UserRole role) async {
    final l10n = context.l10n;
    final toMember = role == UserRole.member;
    final done = await _confirm(
      title: toMember
          ? l10n.adminUsersMakeMemberTitle
          : l10n.adminUsersMakeAdminTitle,
      description: toMember
          ? l10n.adminUsersMakeMemberDescription(user.displayName)
          : l10n.adminUsersMakeAdminDescription(user.displayName),
      confirmLabel: toMember
          ? l10n.adminUsersMakeMember
          : l10n.adminUsersMakeAdmin,
      pendingLabel: l10n.commonSaving,
      run: () => _guarded(
        () => ref.read(bridgeProvider).updateUser(user.id, role: role),
      ),
    );
    if (done && mounted) await _afterUserChange(user.id, deleted: false);
  }

  Future<void> _confirmDelete(
    BridgeUser user,
    List<BridgeTeamMembership> teams,
  ) async {
    final l10n = context.l10n;
    final done = await _confirm(
      title: l10n.adminUsersDeleteUserTitle,
      description: l10n.adminUsersDeleteUserDescription(user.displayName),
      confirmLabel: l10n.adminUsersDeleteUser,
      pendingLabel: l10n.adminUsersDeleting,
      run: () => _guarded(() => ref.read(bridgeProvider).deleteUser(user.id)),
      errorExtraBuilder: (error) => _soleTeamOwnerExtra(error, teams),
    );
    if (done && mounted) await _afterUserChange(user.id, deleted: true);
  }

  Widget _soleTeamOwnerExtra(ApiError error, List<BridgeTeamMembership> teams) {
    if (error.code != ErrorCode.soleTeamOwner) return const SizedBox.shrink();
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final ids = error.teams ?? const <String>[];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          l10n.adminUsersSoleTeamOwnerGuidance,
          style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
        ),
        if (ids.isNotEmpty) ...[
          const SizedBox(height: AxonSpacing.space2),
          for (final id in ids)
            Builder(
              builder: (_) {
                BridgeTeamMembership? known;
                for (final membership in teams) {
                  if (membership.team.id == id) {
                    known = membership;
                    break;
                  }
                }
                if (known != null) {
                  return Padding(
                    padding: const EdgeInsets.symmetric(vertical: 2),
                    child: Text(
                      known.team.name,
                      style: AxonTypography.body.copyWith(color: tokens.ink),
                    ),
                  );
                }
                return Padding(
                  padding: const EdgeInsets.symmetric(vertical: 2),
                  child: Text(
                    id,
                    style: AxonTypography.labelMono.copyWith(
                      color: tokens.inkMuted,
                    ),
                  ),
                );
              },
            ),
        ],
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final async = ref.watch(adminUserDetailProvider(widget.userId));
    final auth = ref.watch(authControllerProvider);
    final selfId = auth is AuthAuthenticated ? auth.me.user.id : '';

    if (async.isLoading) {
      return AxonDialog(
        title: l10n.adminUsersDetailTitle,
        maxWidth: 560,
        child: Text(
          l10n.adminUsersLoadingUser,
          style: AxonTypography.body.copyWith(color: tokens.inkMuted),
        ),
      );
    }
    if (async.hasError) {
      final error = async.error;
      return AxonDialog(
        title: l10n.adminUsersDetailTitle,
        maxWidth: 560,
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
                  ref.invalidate(adminUserDetailProvider(widget.userId)),
            ),
          ],
        ),
      );
    }

    final detail = async.requireValue;
    final user = detail.user;
    final inviterIds = <String>{
      for (final membership in detail.teams)
        if (membership.invitedBy != null && membership.invitedBy!.isNotEmpty)
          membership.invitedBy!,
    };
    for (final id in inviterIds) {
      if (_requestedInviterIds.add(id)) {
        unawaited(_loadInviter(id));
      }
    }

    return AxonDialog(
      title: user.displayName,
      description: l10n.adminUsersDetailDescription,
      maxWidth: 560,
      dismissible: _actionPending == null,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          AxonKeyValueList(
            rows: [
              (
                label: l10n.adminUsersUserId,
                value: Text(
                  user.id,
                  textAlign: TextAlign.right,
                  style: AxonTypography.labelMono.copyWith(
                    color: tokens.inkMuted,
                  ),
                ),
              ),
              (
                label: l10n.adminUsersEmail,
                value: Column(
                  crossAxisAlignment: CrossAxisAlignment.end,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Text(
                      user.email ?? '—',
                      textAlign: TextAlign.right,
                      style: AxonTypography.body.copyWith(color: tokens.ink),
                    ),
                    Text(
                      user.emailVerified
                          ? l10n.adminUsersEmailVerified
                          : l10n.adminUsersEmailUnverified,
                      style: AxonTypography.caption.copyWith(
                        color: tokens.inkMuted,
                      ),
                    ),
                  ],
                ),
              ),
              (
                label: l10n.adminUsersRole,
                value: Text(
                  userRoleLabel(l10n, user.role),
                  style: AxonTypography.labelMono.copyWith(color: tokens.ink),
                ),
              ),
              (
                label: l10n.adminUsersStatus,
                value: UserStatusBadge(status: user.status),
              ),
              (
                label: l10n.adminUsersCreated,
                value: Text(
                  formatDateTime(user.createdAt),
                  style: tabularNumbers(AxonTypography.metric)
                      .copyWith(color: tokens.ink),
                ),
              ),
              (
                label: l10n.adminUsersLastSeen,
                value: Text(
                  user.lastSeenAt == null
                      ? l10n.commonNever
                      : formatDateTime(user.lastSeenAt),
                  style: tabularNumbers(AxonTypography.metric)
                      .copyWith(color: tokens.ink),
                ),
              ),
            ],
          ),
          const SizedBox(height: AxonSpacing.space5),
          Text(
            l10n.adminUsersTeamsTitle.toUpperCase(),
            style: AxonTypography.eyebrow.copyWith(color: tokens.inkMuted),
          ),
          const SizedBox(height: AxonSpacing.space2),
          if (detail.teams.isEmpty)
            Text(
              l10n.adminUsersTeamsEmpty,
              style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
            )
          else
            Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                for (var i = 0; i < detail.teams.length; i++) ...[
                  Padding(
                    padding: const EdgeInsets.symmetric(
                      vertical: AxonSpacing.space2,
                    ),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Row(
                          children: [
                            Expanded(
                              child: Text(
                                detail.teams[i].team.name,
                                style: AxonTypography.bodyStrong.copyWith(
                                  color: tokens.ink,
                                ),
                              ),
                            ),
                            const SizedBox(width: AxonSpacing.space2),
                            Text(
                              teamRoleLabel(l10n, detail.teams[i].role),
                              style: AxonTypography.labelMono.copyWith(
                                color: tokens.inkMuted,
                              ),
                            ),
                          ],
                        ),
                        if (detail.teams[i].invitedBy != null &&
                            detail.teams[i].invitedBy!.isNotEmpty) ...[
                          const SizedBox(height: AxonSpacing.space1),
                          Wrap(
                            crossAxisAlignment: WrapCrossAlignment.center,
                            spacing: AxonSpacing.space1,
                            children: [
                              Text(
                                l10n.adminUsersInvitedBy,
                                style: AxonTypography.caption.copyWith(
                                  color: tokens.inkMuted,
                                ),
                              ),
                              Text(
                                _inviterNames[detail.teams[i].invitedBy!] ??
                                    l10n.commonLoading,
                                style: AxonTypography.caption.copyWith(
                                  color: tokens.inkMuted,
                                ),
                              ),
                            ],
                          ),
                        ],
                      ],
                    ),
                  ),
                  if (i < detail.teams.length - 1)
                    Divider(color: tokens.line, height: 1),
                ],
              ],
            ),
          if (_actionError != null) ...[
            const SizedBox(height: AxonSpacing.space4),
            ProblemAlert.fromApi(l10n, _actionError!),
          ],
          const SizedBox(height: AxonSpacing.space5),
          Wrap(
            spacing: AxonSpacing.space2,
            runSpacing: AxonSpacing.space2,
            children: [
              if (user.status == UserStatus.pending)
                AxonButton(
                  label: _actionPending == 'approve'
                      ? l10n.adminUsersApproving
                      : l10n.adminUsersApprove,
                  variant: AxonButtonVariant.secondary,
                  onPressed: _actionPending == null
                      ? () => _changeStatus(user, UserStatus.active, 'approve')
                      : null,
                ),
              if (user.status == UserStatus.disabled)
                AxonButton(
                  label: _actionPending == 'reenable'
                      ? l10n.commonSaving
                      : l10n.adminUsersReenable,
                  variant: AxonButtonVariant.secondary,
                  onPressed: _actionPending == null
                      ? () => _changeStatus(user, UserStatus.active, 'reenable')
                      : null,
                ),
              if (user.status != UserStatus.disabled)
                AxonButton(
                  label: l10n.adminUsersDisable,
                  variant: AxonButtonVariant.danger,
                  onPressed: _actionPending == null
                      ? () => _confirmDisable(user)
                      : null,
                ),
              if (user.status != UserStatus.pending)
                user.role == UserRole.admin
                    ? AxonButton(
                        label: l10n.adminUsersMakeMember,
                        variant: AxonButtonVariant.secondary,
                        onPressed: _actionPending == null
                            ? () => _changeRole(user, UserRole.member)
                            : null,
                      )
                    : AxonButton(
                        label: l10n.adminUsersMakeAdmin,
                        variant: AxonButtonVariant.secondary,
                        onPressed: _actionPending == null
                            ? () => _changeRole(user, UserRole.admin)
                            : null,
                      ),
              if (user.id != selfId)
                AxonButton(
                  label: l10n.adminUsersDeleteUser,
                  variant: AxonButtonVariant.danger,
                  onPressed: _actionPending == null
                      ? () => _confirmDelete(user, detail.teams)
                      : null,
                ),
            ],
          ),
        ],
      ),
    );
  }
}
