import 'dart:async';
import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../auth/auth_state.dart';
import '../../bridge/api/types.dart';
import '../../bridge/error.dart';
import '../../l10n/l10n.dart';
import '../../providers/teams_provider.dart';
import '../../services/axon_bridge.dart';
import '../../utils/format.dart';
import '../../utils/invite.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_button.dart';
import '../widgets/axon_dialog.dart';
import '../widgets/axon_input.dart';
import '../widgets/axon_link.dart';
import '../widgets/confirm_dialog.dart';
import '../widgets/copy_button.dart';
import '../widgets/page_header.dart';
import '../widgets/problem_alert.dart';
import '../widgets/section_panel.dart';
import '../widgets/status_badge.dart';
import '../widgets/user_status_badge.dart';

Text _eyebrow(BuildContext context, String text, {TextAlign? align}) => Text(
  text.toUpperCase(),
  textAlign: align,
  style: AxonTypography.eyebrow.copyWith(color: context.axonTokens.inkMuted),
);

Widget _buildMemberActions(
  BuildContext context, {
  required BridgeTeamMember member,
  required bool isOwner,
  required String selfId,
  required String? pendingId,
  required ValueChanged<BridgeTeamMember> onMakeOwner,
  required ValueChanged<BridgeTeamMember> onDemote,
  required ValueChanged<BridgeTeamMember> onRemove,
}) {
  if (!isOwner) return const SizedBox.shrink();
  final l10n = context.l10n;
  final pendingThis = pendingId == member.userId;
  final makeOwner = AxonButton(
    key: ValueKey('make-owner-${member.userId}'),
    label: pendingThis ? l10n.commonSaving : l10n.teamsMakeOwner,
    variant: AxonButtonVariant.secondary,
    small: true,
    onPressed: (pendingThis || member.status != UserStatus.active)
        ? null
        : () => onMakeOwner(member),
  );
  return Wrap(
    alignment: WrapAlignment.end,
    spacing: AxonSpacing.space2,
    runSpacing: AxonSpacing.space2,
    children: [
      if (member.role == TeamRole.member)
        member.status != UserStatus.active
            ? Tooltip(
                message: l10n.teamsMakeOwnerNeedsActive,
                excludeFromSemantics: true,
                child: makeOwner,
              )
            : makeOwner
      else
        AxonButton(
          key: ValueKey('make-member-${member.userId}'),
          label: l10n.teamsMakeMember,
          variant: AxonButtonVariant.secondary,
          small: true,
          onPressed: () => onDemote(member),
        ),
      if (member.userId != selfId)
        AxonButton(
          key: ValueKey('remove-member-${member.userId}'),
          label: l10n.teamsRemove,
          variant: AxonButtonVariant.ghostDanger,
          small: true,
          onPressed: () => onRemove(member),
        ),
    ],
  );
}

class TeamDetailScreen extends ConsumerStatefulWidget {
  const TeamDetailScreen({super.key, required this.teamId});

  final String teamId;

  @override
  ConsumerState<TeamDetailScreen> createState() => _TeamDetailScreenState();
}

class _TeamDetailScreenState extends ConsumerState<TeamDetailScreen> {
  String? _makeOwnerPendingId;
  ApiError? _makeOwnerProblem;

  String? get _selfId {
    final state = ref.read(authControllerProvider);
    return state is AuthAuthenticated ? state.me.user.id : null;
  }

  void _refreshMe() {
    unawaited(ref.read(authControllerProvider.notifier).refreshMe());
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

  Future<void> _makeOwner(BridgeTeamMember member) async {
    setState(() {
      _makeOwnerPendingId = member.userId;
      _makeOwnerProblem = null;
    });
    final result = await _guarded(
      () => ref
          .read(bridgeProvider)
          .setMemberRole(widget.teamId, member.userId, TeamRole.owner),
    );
    if (!mounted) return;
    setState(() {
      _makeOwnerPendingId = null;
      _makeOwnerProblem = result.error;
    });
    if (result.ok) {
      ref.invalidate(teamDetailProvider(widget.teamId));
      ref.invalidate(teamInvitesProvider(widget.teamId));
      _refreshMe();
    }
  }

  Future<void> _demote(BridgeTeamMember member, String teamName) async {
    final l10n = context.l10n;
    final done = await _confirm(
      title: l10n.teamsMakeMemberTitle,
      description: l10n.teamsDemoteDescription(member.displayName, teamName),
      confirmLabel: l10n.teamsMakeMember,
      pendingLabel: l10n.commonSaving,
      run: () => _guarded(
        () => ref
            .read(bridgeProvider)
            .setMemberRole(widget.teamId, member.userId, TeamRole.member),
      ),
    );
    if (!done || !mounted) return;
    final self = member.userId == _selfId;
    ref.invalidate(teamDetailProvider(widget.teamId));
    ref.invalidate(teamInvitesProvider(widget.teamId));
    if (self) ref.invalidate(teamsProvider);
    _refreshMe();
  }

  Future<void> _removeMember(BridgeTeamMember member, String teamName) async {
    final l10n = context.l10n;
    final done = await _confirm(
      title: l10n.teamsRemoveTitle,
      description: l10n.teamsRemoveDescription(member.displayName, teamName),
      confirmLabel: l10n.teamsRemove,
      pendingLabel: l10n.teamsRemoving,
      run: () => _guarded(
        () =>
            ref.read(bridgeProvider).removeMember(widget.teamId, member.userId),
      ),
    );
    if (!done || !mounted) return;
    ref.invalidate(teamDetailProvider(widget.teamId));
    ref.invalidate(teamInvitesProvider(widget.teamId));
    _refreshMe();
  }

  Future<void> _leave(String teamName) async {
    final selfId = _selfId;
    if (selfId == null) return;
    final l10n = context.l10n;
    final done = await _confirm(
      title: l10n.teamsLeaveTitle,
      description: l10n.teamsLeaveDescription(teamName),
      confirmLabel: l10n.teamsLeave,
      pendingLabel: l10n.teamsLeaving,
      run: () => _guarded(
        () => ref.read(bridgeProvider).removeMember(widget.teamId, selfId),
      ),
    );
    if (!done || !mounted) return;
    ref.invalidate(teamsProvider);
    _refreshMe();
    context.go('/teams');
  }

  Future<void> _revokeInvite(BridgeInvite invite) async {
    final l10n = context.l10n;
    final who = invite.email ?? l10n.teamsAnyoneWithLink;
    final done = await _confirm(
      title: l10n.teamsRevokeInviteTitle,
      description: l10n.teamsRevokeInviteDescription(who),
      confirmLabel: l10n.teamsRevoke,
      pendingLabel: l10n.teamsRevoking,
      run: () => _guarded(
        () => ref.read(bridgeProvider).revokeInvite(widget.teamId, invite.id),
      ),
    );
    if (!done || !mounted) return;
    ref.invalidate(teamInvitesProvider(widget.teamId));
  }

  Future<void> _deleteTeam(String teamName) async {
    final l10n = context.l10n;
    final done = await _confirm(
      title: l10n.teamsDeleteTitle,
      description: l10n.teamsDeleteDescription(teamName),
      confirmLabel: l10n.teamsDeleteTeam,
      pendingLabel: l10n.teamsDeleting,
      confirmValue: teamName,
      confirmInputLabel: l10n.teamsTeamName,
      run: () => _guarded(
        () => ref.read(bridgeProvider).deleteTeam(widget.teamId, teamName),
      ),
    );
    if (!done || !mounted) return;
    ref.invalidate(teamsProvider);
    _refreshMe();
    context.go('/teams');
  }

  Future<void> _rename(String currentName) async {
    final done = await showAxonDialog<bool>(
      context: context,
      builder: (_) =>
          _RenameTeamDialog(teamId: widget.teamId, initialName: currentName),
    );
    if (done != true || !mounted) return;
    ref.invalidate(teamsProvider);
    ref.invalidate(teamDetailProvider(widget.teamId));
    _refreshMe();
  }

  Future<void> _invite() async {
    await showAxonDialog<void>(
      context: context,
      builder: (_) => _InviteMemberDialog(
        teamId: widget.teamId,
        webUrl: ref.read(authControllerProvider.notifier).authConfig?.webUrl,
      ),
    );
  }

  Widget _invitesBody(
    BuildContext context,
    AsyncValue<List<BridgeInvite>> async,
    bool phone,
  ) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    if (async.isLoading) {
      return Text(
        l10n.teamsInvitesLoading,
        style: AxonTypography.body.copyWith(color: tokens.inkMuted),
      );
    }
    if (async.hasError) {
      final error = async.error;
      return Column(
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
            onPressed: () => ref.invalidate(teamInvitesProvider(widget.teamId)),
          ),
        ],
      );
    }
    final invites = async.requireValue;
    if (invites.isEmpty) {
      return Text(
        l10n.teamsInvitesEmpty,
        style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
      );
    }
    return phone
        ? _InvitesList(invites: invites, onRevoke: _revokeInvite)
        : _InvitesTable(invites: invites, onRevoke: _revokeInvite);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final auth = ref.watch(authControllerProvider);
    final selfId = auth is AuthAuthenticated ? auth.me.user.id : '';
    final async = ref.watch(teamDetailProvider(widget.teamId));
    final phone = MediaQuery.sizeOf(context).width < 600;
    final backLink = AxonLink(
      label: l10n.teamsBack,
      style: AxonTypography.body.copyWith(color: tokens.inkMuted),
      onTap: () => context.go('/teams'),
    );

    if (async.isLoading) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          backLink,
          const SizedBox(height: AxonSpacing.space4),
          Text(
            l10n.teamsLoadingDetail,
            style: AxonTypography.body.copyWith(color: tokens.inkMuted),
          ),
        ],
      );
    }
    if (async.hasError) {
      final error = async.error;
      return Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          backLink,
          const SizedBox(height: AxonSpacing.space4),
          if (error is ApiError)
            ProblemAlert.fromApi(l10n, error)
          else
            ProblemAlert(l10n: l10n),
          const SizedBox(height: AxonSpacing.space3),
          AxonButton(
            label: l10n.commonRetry,
            variant: AxonButtonVariant.secondary,
            onPressed: () => ref.invalidate(teamDetailProvider(widget.teamId)),
          ),
        ],
      );
    }

    final detail = async.requireValue;
    final isOwner = detail.role == TeamRole.owner;
    final invitesAsync = isOwner
        ? ref.watch(teamInvitesProvider(widget.teamId))
        : null;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        backLink,
        const SizedBox(height: AxonSpacing.space4),
        AxonPageHeader(
          title: detail.team.name,
          actions: [
            if (isOwner)
              AxonButton(
                label: l10n.teamsRename,
                variant: AxonButtonVariant.secondary,
                onPressed: () => _rename(detail.team.name),
              ),
            if (isOwner)
              AxonButton(label: l10n.teamsInviteMember, onPressed: _invite),
            AxonButton(
              label: l10n.teamsLeave,
              variant: AxonButtonVariant.danger,
              onPressed: () => _leave(detail.team.name),
            ),
          ],
        ),
        const SizedBox(height: AxonSpacing.space6),
        _eyebrow(context, l10n.teamsMembersTitle),
        const SizedBox(height: AxonSpacing.space2),
        if (_makeOwnerProblem != null) ...[
          ProblemAlert.fromApi(l10n, _makeOwnerProblem!),
          const SizedBox(height: AxonSpacing.space3),
        ],
        if (phone)
          _MembersList(
            members: detail.members,
            isOwner: isOwner,
            selfId: selfId,
            pendingId: _makeOwnerPendingId,
            onMakeOwner: _makeOwner,
            onDemote: (member) => _demote(member, detail.team.name),
            onRemove: (member) => _removeMember(member, detail.team.name),
          )
        else
          _MembersTable(
            members: detail.members,
            isOwner: isOwner,
            selfId: selfId,
            pendingId: _makeOwnerPendingId,
            onMakeOwner: _makeOwner,
            onDemote: (member) => _demote(member, detail.team.name),
            onRemove: (member) => _removeMember(member, detail.team.name),
          ),
        if (isOwner) ...[
          const SizedBox(height: AxonSpacing.space6),
          _eyebrow(context, l10n.teamsOpenInvitesTitle),
          const SizedBox(height: AxonSpacing.space2),
          _invitesBody(context, invitesAsync!, phone),
          const SizedBox(height: AxonSpacing.space6),
          _eyebrow(context, l10n.teamsDangerTitle),
          const SizedBox(height: AxonSpacing.space2),
          Text(
            l10n.teamsDeleteBody,
            style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
          ),
          const SizedBox(height: AxonSpacing.space3),
          AxonButton(
            label: l10n.teamsDeleteTeam,
            variant: AxonButtonVariant.danger,
            onPressed: () => _deleteTeam(detail.team.name),
          ),
        ],
      ],
    );
  }
}

class _MembersTable extends StatelessWidget {
  const _MembersTable({
    required this.members,
    required this.isOwner,
    required this.selfId,
    required this.pendingId,
    required this.onMakeOwner,
    required this.onDemote,
    required this.onRemove,
  });

  final List<BridgeTeamMember> members;
  final bool isOwner;
  final String selfId;
  final String? pendingId;
  final ValueChanged<BridgeTeamMember> onMakeOwner;
  final ValueChanged<BridgeTeamMember> onDemote;
  final ValueChanged<BridgeTeamMember> onRemove;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    return LayoutBuilder(
      builder: (context, constraints) {
        final width = math.max(constraints.maxWidth, 960.0);
        return AxonSurfacePanel(
          child: SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: SizedBox(
              width: width,
              child: Column(
                key: const ValueKey('members-table'),
                mainAxisSize: MainAxisSize.min,
                children: [
                  Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: AxonSpacing.space4,
                      vertical: AxonSpacing.space2,
                    ),
                    child: Row(
                      children: [
                        Expanded(
                          flex: 3,
                          child: _eyebrow(context, l10n.teamsColumnsName),
                        ),
                        Expanded(
                          flex: 3,
                          child: _eyebrow(context, l10n.teamsColumnsEmail),
                        ),
                        Expanded(
                          flex: 3,
                          child: _eyebrow(context, l10n.teamsColumnsStatus),
                        ),
                        Expanded(
                          flex: 2,
                          child: _eyebrow(context, l10n.teamsColumnsRole),
                        ),
                        Expanded(
                          flex: 2,
                          child: _eyebrow(
                            context,
                            l10n.teamsColumnsJoined,
                            align: TextAlign.right,
                          ),
                        ),
                        if (isOwner)
                          SizedBox(
                            width: 220,
                            child: _eyebrow(
                              context,
                              l10n.teamsColumnsActions,
                              align: TextAlign.right,
                            ),
                          ),
                      ],
                    ),
                  ),
                  Divider(color: colors.line, height: 1),
                  for (var i = 0; i < members.length; i++) ...[
                    Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: AxonSpacing.space4,
                        vertical: AxonSpacing.space3,
                      ),
                      child: Row(
                        children: [
                          Expanded(
                            flex: 3,
                            child: Text(
                              members[i].displayName,
                              overflow: TextOverflow.ellipsis,
                              maxLines: 1,
                              style: AxonTypography.bodyStrong.copyWith(
                                color: colors.ink,
                              ),
                            ),
                          ),
                          Expanded(
                            flex: 3,
                            child: Text(
                              members[i].email ?? '—',
                              overflow: TextOverflow.ellipsis,
                              maxLines: 1,
                              style: AxonTypography.body.copyWith(
                                color: colors.inkMuted,
                              ),
                            ),
                          ),
                          Expanded(
                            flex: 3,
                            child: Align(
                              alignment: Alignment.centerLeft,
                              child: UserStatusBadge(status: members[i].status),
                            ),
                          ),
                          Expanded(
                            flex: 2,
                            child: Text(
                              teamRoleLabel(l10n, members[i].role),
                              style: AxonTypography.labelMono.copyWith(
                                color: colors.inkMuted,
                              ),
                            ),
                          ),
                          Expanded(
                            flex: 2,
                            child: Text(
                              formatDate(members[i].joinedAt),
                              textAlign: TextAlign.right,
                              overflow: TextOverflow.ellipsis,
                              maxLines: 1,
                              style: tabularNumbers(AxonTypography.metric)
                                  .copyWith(color: colors.ink),
                            ),
                          ),
                          if (isOwner)
                            SizedBox(
                              width: 220,
                              child: _buildMemberActions(
                                context,
                                member: members[i],
                                isOwner: isOwner,
                                selfId: selfId,
                                pendingId: pendingId,
                                onMakeOwner: onMakeOwner,
                                onDemote: onDemote,
                                onRemove: onRemove,
                              ),
                            ),
                        ],
                      ),
                    ),
                    if (i < members.length - 1)
                      Divider(color: colors.line, height: 1),
                  ],
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

class _MembersList extends StatelessWidget {
  const _MembersList({
    required this.members,
    required this.isOwner,
    required this.selfId,
    required this.pendingId,
    required this.onMakeOwner,
    required this.onDemote,
    required this.onRemove,
  });

  final List<BridgeTeamMember> members;
  final bool isOwner;
  final String selfId;
  final String? pendingId;
  final ValueChanged<BridgeTeamMember> onMakeOwner;
  final ValueChanged<BridgeTeamMember> onDemote;
  final ValueChanged<BridgeTeamMember> onRemove;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    return AxonSurfacePanel(
      child: Column(
        key: const ValueKey('members-list'),
        mainAxisSize: MainAxisSize.min,
        children: [
          for (var i = 0; i < members.length; i++) ...[
            Padding(
              padding: const EdgeInsets.symmetric(vertical: AxonSpacing.space3),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Expanded(
                        child: Text(
                          members[i].displayName,
                          style: AxonTypography.bodyStrong.copyWith(
                            color: colors.ink,
                          ),
                        ),
                      ),
                      const SizedBox(width: AxonSpacing.space2),
                      UserStatusBadge(status: members[i].status),
                    ],
                  ),
                  const SizedBox(height: AxonSpacing.space1),
                  Text(
                    members[i].email ?? '—',
                    style: AxonTypography.body.copyWith(color: colors.inkMuted),
                  ),
                  const SizedBox(height: AxonSpacing.space1),
                  Wrap(
                    spacing: AxonSpacing.space2,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      Text(
                        teamRoleLabel(l10n, members[i].role),
                        style: AxonTypography.labelMono.copyWith(
                          color: colors.inkMuted,
                        ),
                      ),
                      Text(
                        formatDate(members[i].joinedAt),
                        style: tabularNumbers(AxonTypography.metric)
                            .copyWith(color: colors.inkMuted),
                      ),
                    ],
                  ),
                  if (isOwner) ...[
                    const SizedBox(height: AxonSpacing.space2),
                    Align(
                      alignment: Alignment.centerRight,
                      child: _buildMemberActions(
                        context,
                        member: members[i],
                        isOwner: isOwner,
                        selfId: selfId,
                        pendingId: pendingId,
                        onMakeOwner: onMakeOwner,
                        onDemote: onDemote,
                        onRemove: onRemove,
                      ),
                    ),
                  ],
                ],
              ),
            ),
            if (i < members.length - 1) Divider(color: colors.line, height: 1),
          ],
        ],
      ),
    );
  }
}

class _InvitesTable extends StatelessWidget {
  const _InvitesTable({required this.invites, required this.onRevoke});

  final List<BridgeInvite> invites;
  final ValueChanged<BridgeInvite> onRevoke;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    return LayoutBuilder(
      builder: (context, constraints) {
        final width = math.max(constraints.maxWidth, 900.0);
        return AxonSurfacePanel(
          child: SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: SizedBox(
              width: width,
              child: Column(
                key: const ValueKey('invites-table'),
                mainAxisSize: MainAxisSize.min,
                children: [
                  Padding(
                    padding: const EdgeInsets.symmetric(
                      horizontal: AxonSpacing.space4,
                      vertical: AxonSpacing.space2,
                    ),
                    child: Row(
                      children: [
                        Expanded(
                          flex: 3,
                          child: _eyebrow(context, l10n.teamsColumnsEmail),
                        ),
                        Expanded(
                          flex: 2,
                          child: _eyebrow(
                            context,
                            l10n.teamsColumnsExpires,
                            align: TextAlign.right,
                          ),
                        ),
                        Expanded(
                          flex: 2,
                          child: _eyebrow(
                            context,
                            l10n.teamsColumnsCreated,
                            align: TextAlign.right,
                          ),
                        ),
                        SizedBox(
                          width: 160,
                          child: _eyebrow(
                            context,
                            l10n.teamsColumnsActions,
                            align: TextAlign.right,
                          ),
                        ),
                      ],
                    ),
                  ),
                  Divider(color: colors.line, height: 1),
                  for (var i = 0; i < invites.length; i++) ...[
                    Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: AxonSpacing.space4,
                        vertical: AxonSpacing.space3,
                      ),
                      child: Row(
                        children: [
                          Expanded(
                            flex: 3,
                            child: Text(
                              invites[i].email ?? l10n.teamsAnyoneWithLink,
                              overflow: TextOverflow.ellipsis,
                              maxLines: 1,
                              style: AxonTypography.body.copyWith(
                                color: colors.ink,
                              ),
                            ),
                          ),
                          Expanded(
                            flex: 2,
                            child: Text(
                              formatDateTime(invites[i].expiresAt),
                              textAlign: TextAlign.right,
                              overflow: TextOverflow.ellipsis,
                              maxLines: 1,
                              style: tabularNumbers(AxonTypography.metric)
                                  .copyWith(color: colors.ink),
                            ),
                          ),
                          Expanded(
                            flex: 2,
                            child: Text(
                              formatDateTime(invites[i].createdAt),
                              textAlign: TextAlign.right,
                              overflow: TextOverflow.ellipsis,
                              maxLines: 1,
                              style: tabularNumbers(AxonTypography.metric)
                                  .copyWith(color: colors.ink),
                            ),
                          ),
                          SizedBox(
                            width: 160,
                            child: Align(
                              alignment: Alignment.centerRight,
                              child: AxonButton(
                                key: ValueKey('revoke-invite-${invites[i].id}'),
                                label: l10n.teamsRevoke,
                                variant: AxonButtonVariant.ghostDanger,
                                small: true,
                                onPressed: () => onRevoke(invites[i]),
                              ),
                            ),
                          ),
                        ],
                      ),
                    ),
                    if (i < invites.length - 1)
                      Divider(color: colors.line, height: 1),
                  ],
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

class _InvitesList extends StatelessWidget {
  const _InvitesList({required this.invites, required this.onRevoke});

  final List<BridgeInvite> invites;
  final ValueChanged<BridgeInvite> onRevoke;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    final metricStyle = tabularNumbers(AxonTypography.metric)
        .copyWith(color: colors.inkMuted);
    return AxonSurfacePanel(
      child: Column(
        key: const ValueKey('invites-list'),
        mainAxisSize: MainAxisSize.min,
        children: [
          for (var i = 0; i < invites.length; i++) ...[
            Padding(
              padding: const EdgeInsets.symmetric(vertical: AxonSpacing.space3),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Expanded(
                        child: Text(
                          invites[i].email ?? l10n.teamsAnyoneWithLink,
                          style: AxonTypography.body.copyWith(
                            color: colors.ink,
                          ),
                        ),
                      ),
                      const SizedBox(width: AxonSpacing.space2),
                      AxonButton(
                        key: ValueKey('revoke-invite-${invites[i].id}'),
                        label: l10n.teamsRevoke,
                        variant: AxonButtonVariant.ghostDanger,
                        small: true,
                        onPressed: () => onRevoke(invites[i]),
                      ),
                    ],
                  ),
                  const SizedBox(height: AxonSpacing.space1),
                  Row(
                    children: [
                      Expanded(
                        child: _eyebrow(context, l10n.teamsColumnsExpires),
                      ),
                      Flexible(
                        child: Text(
                          formatDateTime(invites[i].expiresAt),
                          textAlign: TextAlign.right,
                          style: metricStyle,
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: AxonSpacing.space1),
                  Row(
                    children: [
                      Expanded(
                        child: _eyebrow(context, l10n.teamsColumnsCreated),
                      ),
                      Flexible(
                        child: Text(
                          formatDateTime(invites[i].createdAt),
                          textAlign: TextAlign.right,
                          style: metricStyle,
                        ),
                      ),
                    ],
                  ),
                ],
              ),
            ),
            if (i < invites.length - 1) Divider(color: colors.line, height: 1),
          ],
        ],
      ),
    );
  }
}

class _RenameTeamDialog extends ConsumerStatefulWidget {
  const _RenameTeamDialog({required this.teamId, required this.initialName});

  final String teamId;
  final String initialName;

  @override
  ConsumerState<_RenameTeamDialog> createState() => _RenameTeamDialogState();
}

class _RenameTeamDialogState extends ConsumerState<_RenameTeamDialog> {
  late final TextEditingController _nameController;
  String? _nameError;
  ApiError? _problem;
  bool _saving = false;

  @override
  void initState() {
    super.initState();
    _nameController = TextEditingController(text: widget.initialName);
  }

  @override
  void dispose() {
    _nameController.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final l10n = context.l10n;
    if (!isValidName(_nameController.text)) {
      setState(() {
        _nameError = l10n.teamsNameError;
        _problem = null;
      });
      return;
    }
    setState(() {
      _nameError = null;
      _saving = true;
      _problem = null;
    });
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    try {
      await ref
          .read(bridgeProvider)
          .renameTeam(widget.teamId, _nameController.text.trim());
      if (!mounted || !controller.isCurrentSession(gen)) return;
      Navigator.of(context).pop(true);
    } catch (error) {
      if (!mounted || !controller.isCurrentSession(gen)) return;
      final api = controller.handleError(error);
      if (!mounted) return;
      if (api == null) {
        Navigator.of(context).maybePop();
        return;
      }
      setState(() {
        _saving = false;
        _problem = api;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    return AxonDialog(
      title: l10n.teamsRenameTitle,
      description: l10n.teamsRenameDescription,
      dismissible: !_saving,
      actions: [
        AxonButton(
          label: l10n.commonCancel,
          variant: AxonButtonVariant.secondary,
          onPressed: _saving ? null : () => Navigator.of(context).pop(),
        ),
        AxonButton(
          label: _saving ? l10n.commonSaving : l10n.commonSave,
          onPressed: _saving ? null : _submit,
        ),
      ],
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          AxonTextField(
            label: l10n.teamsTeamName,
            controller: _nameController,
            error: _nameError,
          ),
          if (_problem != null) ...[
            const SizedBox(height: AxonSpacing.space4),
            ProblemAlert.fromApi(l10n, _problem!),
          ],
        ],
      ),
    );
  }
}

class _InviteMemberDialog extends ConsumerStatefulWidget {
  const _InviteMemberDialog({required this.teamId, this.webUrl});

  final String teamId;
  final String? webUrl;

  @override
  ConsumerState<_InviteMemberDialog> createState() =>
      _InviteMemberDialogState();
}

class _InviteMemberDialogState extends ConsumerState<_InviteMemberDialog> {
  final _emailController = TextEditingController();
  ApiError? _problem;
  bool _creating = false;
  bool _reveal = false;
  String? _createdCode;

  @override
  void dispose() {
    _createdCode = null;
    _emailController.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    setState(() {
      _creating = true;
      _problem = null;
    });
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    try {
      final email = _emailController.text.trim();
      final created = await ref
          .read(bridgeProvider)
          .createInvite(widget.teamId, email: email.isEmpty ? null : email);
      if (!mounted || !controller.isCurrentSession(gen)) return;
      ref.invalidate(teamInvitesProvider(widget.teamId));
      setState(() {
        _creating = false;
        _reveal = true;
        _createdCode = created.code;
      });
    } catch (error) {
      if (!mounted || !controller.isCurrentSession(gen)) return;
      final api = controller.handleError(error);
      if (!mounted) return;
      if (api == null) {
        Navigator.of(context).maybePop();
        return;
      }
      setState(() {
        _creating = false;
        _problem = api;
      });
    }
  }

  void _closeReveal() {
    setState(() {
      _createdCode = null;
      _reveal = false;
    });
    Navigator.of(context).pop();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    final code = _createdCode;
    if (_reveal && code != null) {
      final link = buildInviteLink(widget.webUrl, code);
      return AxonDialog(
        title: l10n.teamsInviteCreatedTitle,
        description: l10n.teamsInviteWarning,
        dismissible: false,
        actions: [AxonButton(label: l10n.teamsDone, onPressed: _closeReveal)],
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            AxonStatusBadge(
              status: AxonStatus.warn,
              label: l10n.teamsShownOnce,
            ),
            const SizedBox(height: AxonSpacing.space3),
            Container(
              width: double.infinity,
              padding: const EdgeInsets.all(AxonSpacing.space3),
              decoration: BoxDecoration(
                color: colors.raised,
                borderRadius: BorderRadius.circular(AxonRadius.md),
                border: Border.all(
                  color: colors.line,
                  width: AxonLayout.hairline,
                ),
              ),
              child: SelectableText(
                link,
                style: AxonTypography.code.copyWith(color: colors.ink),
              ),
            ),
            const SizedBox(height: AxonSpacing.space3),
            AxonCopyButton(value: link),
          ],
        ),
      );
    }

    return AxonDialog(
      title: l10n.teamsInviteTitle,
      description: l10n.teamsInviteDescription,
      dismissible: !_creating,
      actions: [
        AxonButton(
          label: l10n.commonCancel,
          variant: AxonButtonVariant.secondary,
          onPressed: _creating ? null : () => Navigator.of(context).pop(),
        ),
        AxonButton(
          label: _creating ? l10n.teamsCreating : l10n.teamsCreateInvite,
          onPressed: _creating ? null : _submit,
        ),
      ],
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          AxonTextField(
            label: l10n.teamsEmailLabel,
            controller: _emailController,
            keyboardType: TextInputType.emailAddress,
            helper: l10n.teamsEmailHelp,
          ),
          if (_problem != null) ...[
            const SizedBox(height: AxonSpacing.space4),
            ProblemAlert.fromApi(l10n, _problem!),
          ],
        ],
      ),
    );
  }
}
