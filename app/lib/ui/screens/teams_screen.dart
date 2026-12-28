import 'dart:async';
import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../bridge/api/types.dart';
import '../../bridge/error.dart';
import '../../l10n/l10n.dart';
import '../../providers/teams_provider.dart';
import '../../services/axon_bridge.dart';
import '../../utils/format.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_button.dart';
import '../widgets/axon_dialog.dart';
import '../widgets/axon_input.dart';
import '../widgets/axon_link.dart';
import '../widgets/page_header.dart';
import '../widgets/problem_alert.dart';
import '../widgets/redeem_invite_dialog.dart';
import '../widgets/section_panel.dart';

Text _eyebrow(BuildContext context, String text, {TextAlign? align}) => Text(
  text.toUpperCase(),
  textAlign: align,
  style: AxonTypography.eyebrow.copyWith(color: context.axonTokens.inkMuted),
);

void _openTeam(BuildContext context, WidgetRef ref, String teamId) {
  context.go('/teams/$teamId');
  ref.invalidate(teamsProvider);
  unawaited(ref.read(authControllerProvider.notifier).refreshMe());
}

Future<void> _showCreateTeamDialog(BuildContext context, WidgetRef ref) async {
  final created = await showAxonDialog<BridgeTeam>(
    context: context,
    builder: (_) => const _CreateTeamDialog(),
  );
  if (created == null || !context.mounted) return;
  _openTeam(context, ref, created.id);
}

Future<void> _showJoinInviteDialog(BuildContext context, WidgetRef ref) async {
  final joined = await showRedeemInviteDialog(context, ref);
  if (joined == null || !context.mounted) return;
  _openTeam(context, ref, joined.team.id);
}

class TeamsScreen extends ConsumerWidget {
  const TeamsScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final async = ref.watch(teamsProvider);
    final phone = MediaQuery.sizeOf(context).width < 600;

    Widget body;
    if (async.isLoading) {
      body = Text(
        l10n.teamsLoading,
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
            onPressed: () => ref.invalidate(teamsProvider),
          ),
        ],
      );
    } else {
      final teams = async.requireValue;
      if (teams.isEmpty) {
        body = Text(
          l10n.teamsEmpty,
          style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
        );
      } else if (phone) {
        body = _TeamsList(teams: teams);
      } else {
        body = _TeamsTable(teams: teams);
      }
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        AxonPageHeader(
          title: l10n.teamsTitle,
          description: l10n.teamsDescription,
          actions: [
            AxonButton(
              label: l10n.teamsJoinWithInvite,
              variant: AxonButtonVariant.secondary,
              onPressed: () => _showJoinInviteDialog(context, ref),
            ),
            AxonButton(
              label: l10n.teamsCreate,
              onPressed: () => _showCreateTeamDialog(context, ref),
            ),
          ],
        ),
        const SizedBox(height: AxonSpacing.space6),
        body,
      ],
    );
  }
}

class _TeamsTable extends StatelessWidget {
  const _TeamsTable({required this.teams});

  final List<BridgeTeamMembership> teams;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    return LayoutBuilder(
      builder: (context, constraints) {
        final width = math.max(constraints.maxWidth, 520.0);
        return AxonSurfacePanel(
          child: SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: SizedBox(
              width: width,
              child: Column(
                key: const ValueKey('teams-table'),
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
                          child: _eyebrow(context, l10n.teamsColumnsTeam),
                        ),
                        Expanded(
                          flex: 2,
                          child: _eyebrow(context, l10n.teamsColumnsRole),
                        ),
                        Expanded(
                          flex: 2,
                          child: _eyebrow(
                            context,
                            l10n.teamsColumnsCreated,
                            align: TextAlign.right,
                          ),
                        ),
                      ],
                    ),
                  ),
                  Divider(color: colors.line, height: 1),
                  for (var i = 0; i < teams.length; i++) ...[
                    Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: AxonSpacing.space4,
                        vertical: AxonSpacing.space3,
                      ),
                      child: Row(
                        children: [
                          Expanded(
                            flex: 3,
                            child: AxonLink(
                              label: teams[i].team.name,
                              style: AxonTypography.bodyStrong.copyWith(
                                color: colors.ink,
                              ),
                              onTap: () =>
                                  context.go('/teams/${teams[i].team.id}'),
                            ),
                          ),
                          Expanded(
                            flex: 2,
                            child: Text(
                              teamRoleLabel(l10n, teams[i].role),
                              style: AxonTypography.labelMono.copyWith(
                                color: colors.inkMuted,
                              ),
                            ),
                          ),
                          Expanded(
                            flex: 2,
                            child: Text(
                              formatDate(teams[i].team.createdAt),
                              textAlign: TextAlign.right,
                              overflow: TextOverflow.ellipsis,
                              maxLines: 1,
                              style: tabularNumbers(AxonTypography.metric)
                                  .copyWith(color: colors.ink),
                            ),
                          ),
                        ],
                      ),
                    ),
                    if (i < teams.length - 1)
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

class _TeamsList extends StatelessWidget {
  const _TeamsList({required this.teams});

  final List<BridgeTeamMembership> teams;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.axonTokens;
    return AxonSurfacePanel(
      child: Column(
        key: const ValueKey('teams-list'),
        mainAxisSize: MainAxisSize.min,
        children: [
          for (var i = 0; i < teams.length; i++) ...[
            Padding(
              padding: const EdgeInsets.symmetric(vertical: AxonSpacing.space3),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        AxonLink(
                          label: teams[i].team.name,
                          style: AxonTypography.bodyStrong.copyWith(
                            color: colors.ink,
                          ),
                          onTap: () => context.go('/teams/${teams[i].team.id}'),
                        ),
                        Text(
                          teamRoleLabel(l10n, teams[i].role),
                          style: AxonTypography.labelMono.copyWith(
                            color: colors.inkMuted,
                          ),
                        ),
                      ],
                    ),
                  ),
                  const SizedBox(width: AxonSpacing.space2),
                  Text(
                    formatDate(teams[i].team.createdAt),
                    style: tabularNumbers(AxonTypography.metric)
                        .copyWith(color: colors.inkMuted),
                  ),
                ],
              ),
            ),
            if (i < teams.length - 1) Divider(color: colors.line, height: 1),
          ],
        ],
      ),
    );
  }
}

class _CreateTeamDialog extends ConsumerStatefulWidget {
  const _CreateTeamDialog();

  @override
  ConsumerState<_CreateTeamDialog> createState() => _CreateTeamDialogState();
}

class _CreateTeamDialogState extends ConsumerState<_CreateTeamDialog> {
  final _nameController = TextEditingController();
  String? _nameError;
  ApiError? _problem;
  bool _creating = false;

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
      _creating = true;
      _problem = null;
    });
    final controller = ref.read(authControllerProvider.notifier);
    final gen = controller.sessionGeneration;
    try {
      final created = await ref
          .read(bridgeProvider)
          .createTeam(_nameController.text.trim());
      if (!mounted || !controller.isCurrentSession(gen)) return;
      Navigator.of(context).pop(created);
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

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    return AxonDialog(
      title: l10n.teamsCreateTitle,
      description: l10n.teamsCreateDescription,
      dismissible: !_creating,
      actions: [
        AxonButton(
          label: l10n.commonCancel,
          variant: AxonButtonVariant.secondary,
          onPressed: _creating ? null : () => Navigator.of(context).pop(),
        ),
        AxonButton(
          label: _creating ? l10n.teamsCreating : l10n.teamsCreate,
          onPressed: _creating ? null : _submit,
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
