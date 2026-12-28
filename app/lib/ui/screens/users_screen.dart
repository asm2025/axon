import 'dart:async';
import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';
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
import '../widgets/axon_button.dart';
import '../widgets/axon_input.dart';
import '../widgets/ownerless_teams_section.dart';
import '../widgets/page_header.dart';
import '../widgets/pagination.dart';
import '../widgets/problem_alert.dart';
import '../widgets/section_panel.dart';
import '../widgets/user_detail_dialog.dart';
import '../widgets/user_status_badge.dart';

Text _eyebrow(BuildContext context, String text, {TextAlign? align}) => Text(
  text.toUpperCase(),
  textAlign: align,
  style: AxonTypography.eyebrow.copyWith(color: context.axonTokens.inkMuted),
);

class UsersScreen extends ConsumerStatefulWidget {
  const UsersScreen({super.key});

  @override
  ConsumerState<UsersScreen> createState() => _UsersScreenState();
}

class _UsersScreenState extends ConsumerState<UsersScreen> {
  final _searchController = TextEditingController();
  Timer? _debounce;
  String _search = '';
  UserStatus? _status;
  int _page = 1;
  String? _approvingId;
  ApiError? _approveProblem;

  @override
  void dispose() {
    _debounce?.cancel();
    _searchController.dispose();
    super.dispose();
  }

  void _onSearchChanged(String value) {
    _debounce?.cancel();
    _debounce = Timer(const Duration(milliseconds: 200), () {
      if (!mounted) return;
      setState(() {
        _search = value.trim();
        _page = 1;
      });
    });
  }

  Future<void> _approve(BridgeUser user) async {
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    final auth = ref.read(authControllerProvider);
    final selfId = auth is AuthAuthenticated ? auth.me.user.id : '';
    setState(() {
      _approvingId = user.id;
      _approveProblem = null;
    });
    try {
      await ref
          .read(bridgeProvider)
          .updateUser(user.id, status: UserStatus.active);
      if (!mounted || !controller.isCurrentSession(gen)) return;
      invalidateAdminUsers(ref);
      if (user.id == selfId) unawaited(controller.refreshMe());
      if (mounted) setState(() => _approvingId = null);
    } catch (error) {
      if (!mounted || !controller.isCurrentSession(gen)) return;
      final api = controller.handleError(error);
      if (!mounted) return;
      setState(() {
        _approvingId = null;
        _approveProblem = api;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final query = (search: _search, status: _status, page: _page);
    final async = ref.watch(adminUsersProvider(query));
    final phone = MediaQuery.sizeOf(context).width < 600;

    Widget body;
    if (async.isLoading) {
      body = Text(
        l10n.adminUsersLoading,
        style: AxonTypography.body.copyWith(color: tokens.inkMuted),
      );
    } else if (async.hasError) {
      final error = async.error;
      body = Column(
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
            onPressed: () => ref.invalidate(adminUsersProvider(query)),
          ),
        ],
      );
    } else {
      final data = async.requireValue;
      if (data.items.isEmpty) {
        body = Text(
          l10n.adminUsersEmpty,
          style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
        );
      } else if (phone) {
        body = _UsersList(
          users: data.items,
          approvingId: _approvingId,
          onApprove: _approve,
          onDetails: (user) => showUserDetailDialog(context, ref, user.id),
        );
      } else {
        body = _UsersTable(
          users: data.items,
          approvingId: _approvingId,
          onApprove: _approve,
          onDetails: (user) => showUserDetailDialog(context, ref, user.id),
        );
      }
    }

    final filters = <(UserStatus?, String)>[
      (null, l10n.adminUsersFilterAll),
      (UserStatus.pending, l10n.adminUsersFilterPending),
      (UserStatus.active, l10n.adminUsersFilterActive),
      (UserStatus.disabled, l10n.adminUsersFilterDisabled),
    ];

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        AxonPageHeader(
          title: l10n.adminUsersTitle,
          description: l10n.adminUsersDescription,
        ),
        const SizedBox(height: AxonSpacing.space6),
        const OwnerlessTeamsSection(),
        ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 420),
          child: AxonTextField(
            label: l10n.adminUsersSearchLabel,
            controller: _searchController,
            hideLabel: true,
            placeholder: l10n.adminUsersSearchPlaceholder,
            leadingIcon: const Icon(LucideIcons.search),
            onChanged: _onSearchChanged,
          ),
        ),
        const SizedBox(height: AxonSpacing.space3),
        Wrap(
          spacing: AxonSpacing.space2,
          runSpacing: AxonSpacing.space2,
          children: [
            for (final (status, label) in filters)
              AxonButton(
                label: label,
                variant: _status == status
                    ? AxonButtonVariant.secondary
                    : AxonButtonVariant.ghost,
                small: true,
                selected: _status == status,
                onPressed: () => setState(() {
                  _status = status;
                  _page = 1;
                }),
              ),
          ],
        ),
        if (_approveProblem != null) ...[
          const SizedBox(height: AxonSpacing.space3),
          ProblemAlert.fromApi(l10n, _approveProblem!),
        ],
        const SizedBox(height: AxonSpacing.space4),
        body,
        if (!async.isLoading && !async.hasError && async.hasValue) ...[
          const SizedBox(height: AxonSpacing.space3),
          AxonPagination(
            page: _page,
            pageSize: 20,
            total: async.requireValue.total.toInt(),
            onPageChange: (next) => setState(() => _page = next),
          ),
        ],
      ],
    );
  }
}

class _UsersTable extends StatelessWidget {
  const _UsersTable({
    required this.users,
    required this.approvingId,
    required this.onApprove,
    required this.onDetails,
  });

  final List<BridgeUser> users;
  final String? approvingId;
  final ValueChanged<BridgeUser> onApprove;
  final ValueChanged<BridgeUser> onDetails;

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
                key: const ValueKey('admin-users-table'),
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
                          child: _eyebrow(context, l10n.adminUsersColumnsUser),
                        ),
                        Expanded(
                          flex: 2,
                          child: _eyebrow(context, l10n.adminUsersColumnsRole),
                        ),
                        Expanded(
                          flex: 2,
                          child: _eyebrow(
                            context,
                            l10n.adminUsersColumnsStatus,
                          ),
                        ),
                        Expanded(
                          flex: 2,
                          child: _eyebrow(
                            context,
                            l10n.adminUsersColumnsLastSeen,
                            align: TextAlign.right,
                          ),
                        ),
                        SizedBox(
                          width: 260,
                          child: _eyebrow(
                            context,
                            l10n.adminUsersColumnsActions,
                            align: TextAlign.right,
                          ),
                        ),
                      ],
                    ),
                  ),
                  Divider(color: colors.line, height: 1),
                  for (var i = 0; i < users.length; i++) ...[
                    Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: AxonSpacing.space4,
                        vertical: AxonSpacing.space3,
                      ),
                      child: Row(
                        children: [
                          Expanded(
                            flex: 3,
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                Text(
                                  users[i].displayName,
                                  overflow: TextOverflow.ellipsis,
                                  maxLines: 1,
                                  style: AxonTypography.bodyStrong.copyWith(
                                    color: colors.ink,
                                  ),
                                ),
                                Text(
                                  users[i].email ?? '—',
                                  overflow: TextOverflow.ellipsis,
                                  maxLines: 1,
                                  style: AxonTypography.caption.copyWith(
                                    color: colors.inkMuted,
                                  ),
                                ),
                              ],
                            ),
                          ),
                          Expanded(
                            flex: 2,
                            child: Text(
                              userRoleLabel(l10n, users[i].role),
                              overflow: TextOverflow.ellipsis,
                              maxLines: 1,
                              style: AxonTypography.labelMono.copyWith(
                                color: colors.inkMuted,
                              ),
                            ),
                          ),
                          Expanded(
                            flex: 2,
                            child: Align(
                              alignment: Alignment.centerLeft,
                              child: UserStatusBadge(status: users[i].status),
                            ),
                          ),
                          Expanded(
                            flex: 2,
                            child: Text(
                              users[i].lastSeenAt == null
                                  ? l10n.commonNever
                                  : formatDateTime(users[i].lastSeenAt),
                              textAlign: TextAlign.right,
                              overflow: TextOverflow.ellipsis,
                              maxLines: 1,
                              style: tabularNumbers(AxonTypography.metric)
                                  .copyWith(color: colors.ink),
                            ),
                          ),
                          SizedBox(
                            width: 260,
                            child: _userActions(
                              context,
                              users[i],
                              approvingId: approvingId,
                              onApprove: onApprove,
                              onDetails: onDetails,
                            ),
                          ),
                        ],
                      ),
                    ),
                    if (i < users.length - 1)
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

class _UsersList extends StatelessWidget {
  const _UsersList({
    required this.users,
    required this.approvingId,
    required this.onApprove,
    required this.onDetails,
  });

  final List<BridgeUser> users;
  final String? approvingId;
  final ValueChanged<BridgeUser> onApprove;
  final ValueChanged<BridgeUser> onDetails;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    return AxonSurfacePanel(
      child: Column(
        key: const ValueKey('admin-users-list'),
        mainAxisSize: MainAxisSize.min,
        children: [
          for (var i = 0; i < users.length; i++) ...[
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
                          users[i].displayName,
                          style: AxonTypography.bodyStrong.copyWith(
                            color: colors.ink,
                          ),
                        ),
                      ),
                      const SizedBox(width: AxonSpacing.space2),
                      UserStatusBadge(status: users[i].status),
                    ],
                  ),
                  const SizedBox(height: AxonSpacing.space1),
                  Text(
                    users[i].email ?? '—',
                    style: AxonTypography.caption.copyWith(
                      color: colors.inkMuted,
                    ),
                  ),
                  const SizedBox(height: AxonSpacing.space1),
                  Wrap(
                    spacing: AxonSpacing.space2,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      Text(
                        userRoleLabel(l10n, users[i].role),
                        style: AxonTypography.labelMono.copyWith(
                          color: colors.inkMuted,
                        ),
                      ),
                      Text(
                        users[i].lastSeenAt == null
                            ? l10n.commonNever
                            : formatDateTime(users[i].lastSeenAt),
                        style: tabularNumbers(AxonTypography.metric)
                            .copyWith(color: colors.inkMuted),
                      ),
                    ],
                  ),
                  const SizedBox(height: AxonSpacing.space2),
                  Align(
                    alignment: Alignment.centerRight,
                    child: _userActions(
                      context,
                      users[i],
                      approvingId: approvingId,
                      onApprove: onApprove,
                      onDetails: onDetails,
                    ),
                  ),
                ],
              ),
            ),
            if (i < users.length - 1) Divider(color: colors.line, height: 1),
          ],
        ],
      ),
    );
  }
}

Widget _userActions(
  BuildContext context,
  BridgeUser user, {
  required String? approvingId,
  required ValueChanged<BridgeUser> onApprove,
  required ValueChanged<BridgeUser> onDetails,
}) {
  final l10n = context.l10n;
  final approving = approvingId == user.id;
  return Wrap(
    alignment: WrapAlignment.end,
    spacing: AxonSpacing.space2,
    runSpacing: AxonSpacing.space2,
    children: [
      if (user.status == UserStatus.pending)
        AxonButton(
          key: ValueKey('approve-user-${user.id}'),
          label: approving ? l10n.adminUsersApproving : l10n.adminUsersApprove,
          variant: AxonButtonVariant.secondary,
          small: true,
          onPressed: approving ? null : () => onApprove(user),
        ),
      AxonButton(
        key: ValueKey('details-user-${user.id}'),
        label: l10n.adminUsersDetails,
        variant: AxonButtonVariant.ghost,
        small: true,
        onPressed: () => onDetails(user),
      ),
    ],
  );
}
