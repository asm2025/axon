import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../auth/auth_state.dart';
import '../../bridge/error.dart';
import '../../l10n/l10n.dart';
import '../../providers/teams_provider.dart';
import '../../services/axon_bridge.dart';
import '../../utils/format.dart';
import '../../utils/invite.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_button.dart';
import '../widgets/axon_input.dart';
import '../widgets/invite_redemption_controller.dart';
import '../widgets/problem_alert.dart';
import '../widgets/section_panel.dart';
import 'status_layout.dart';

class InviteScreen extends ConsumerStatefulWidget {
  const InviteScreen({super.key, this.code});

  final String? code;

  @override
  ConsumerState<InviteScreen> createState() => _InviteScreenState();
}

class _InviteScreenState extends ConsumerState<InviteScreen> {
  late final InviteRedemptionController _flow;
  final _rawController = TextEditingController();
  String? _inputError;
  ApiError? _refreshProblem;

  String get _widgetCode => widget.code?.trim() ?? '';

  @override
  void initState() {
    super.initState();
    _flow = InviteRedemptionController(
      bridge: ref.read(bridgeProvider),
      controller: ref.read(authControllerProvider.notifier),
    )..addListener(_onFlow);
    if (_widgetCode.isNotEmpty) {
      unawaited(_flow.inspect(_widgetCode));
    }
  }

  @override
  void didUpdateWidget(covariant InviteScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    final code = _widgetCode;
    final oldCode = oldWidget.code?.trim() ?? '';
    if (code != oldCode) {
      _flow.reset();
      if (code.isNotEmpty) unawaited(_flow.inspect(code));
    }
  }

  void _onFlow() {
    if (mounted) setState(() {});
  }

  @override
  void dispose() {
    _flow.removeListener(_onFlow);
    _flow.dispose();
    _rawController.dispose();
    super.dispose();
  }

  Future<void> _submitPaste() async {
    final code = extractInviteCode(_rawController.text);
    if (code.isEmpty) {
      setState(() => _inputError = context.l10n.inviteCodeError);
      return;
    }
    setState(() => _inputError = null);
    await _flow.inspect(code);
  }

  Future<void> _join() async {
    setState(() => _refreshProblem = null);
    final joined = await _flow.join();
    if (!mounted || joined == null) return;
    final controller = ref.read(authControllerProvider.notifier);
    final auth = ref.read(authControllerProvider);
    if (auth is AuthPending) {
      final result = await controller.refreshMe();
      if (!mounted) return;
      if (result.error != null) {
        setState(() => _refreshProblem = result.error);
        return;
      }
      context.go('/pending?joined=${Uri.encodeComponent(joined.team.name)}');
    } else {
      ref.invalidate(teamsProvider);
      unawaited(controller.refreshMe());
      if (mounted) context.go('/teams/${joined.team.id}');
    }
  }

  Widget _body(BuildContext context, bool pending) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final preview = _flow.preview;
    final problem = _flow.problem ?? _refreshProblem;
    final phase = _flow.phase;
    final cancelTarget = pending ? '/pending' : '/';

    if (preview != null) {
      final joining = phase == InviteRedemptionPhase.joining;
      return AxonSurfacePanel(
        padding: const EdgeInsets.all(AxonSpacing.space4),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              l10n.inviteTeamLabel.toUpperCase(),
              style: AxonTypography.eyebrow.copyWith(color: tokens.inkMuted),
            ),
            const SizedBox(height: AxonSpacing.space1),
            Text(
              preview.teamName,
              style: AxonTypography.heading2.copyWith(color: tokens.ink),
            ),
            const SizedBox(height: AxonSpacing.space1),
            Text(
              l10n.inviteExpires(formatDateTime(preview.expiresAt)),
              style: AxonTypography.caption.copyWith(color: tokens.inkMuted),
            ),
            if (problem != null) ...[
              const SizedBox(height: AxonSpacing.space4),
              ProblemAlert.fromApi(l10n, problem),
            ],
            const SizedBox(height: AxonSpacing.space4),
            Wrap(
              spacing: AxonSpacing.space2,
              runSpacing: AxonSpacing.space2,
              children: [
                AxonButton(
                  label: joining ? l10n.inviteJoining : l10n.inviteJoin,
                  onPressed: joining ? null : _join,
                ),
                AxonButton(
                  label: l10n.inviteCancel,
                  variant: AxonButtonVariant.ghost,
                  onPressed: joining ? null : () => context.go(cancelTarget),
                ),
              ],
            ),
          ],
        ),
      );
    }

    if (_widgetCode.isNotEmpty) {
      if (problem != null) {
        return Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            ProblemAlert.fromApi(l10n, problem),
            const SizedBox(height: AxonSpacing.space3),
            Wrap(
              spacing: AxonSpacing.space2,
              runSpacing: AxonSpacing.space2,
              children: [
                AxonButton(
                  label: l10n.commonRetry,
                  variant: AxonButtonVariant.secondary,
                  onPressed: () => _flow.inspect(_widgetCode),
                ),
                AxonButton(
                  label: l10n.inviteCancel,
                  variant: AxonButtonVariant.ghost,
                  onPressed: () => context.go(cancelTarget),
                ),
              ],
            ),
          ],
        );
      }
      return Text(
        l10n.inviteCheckingInvite,
        style: AxonTypography.body.copyWith(color: tokens.inkMuted),
      );
    }

    final inspecting = phase == InviteRedemptionPhase.inspecting;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        AxonTextField(
          label: l10n.inviteCodeLabel,
          controller: _rawController,
          mono: true,
          placeholder: l10n.inviteCodePlaceholder,
          helper: l10n.inviteCodeHelp,
          error: _inputError,
          onChanged: (_) {
            if (_inputError != null) setState(() => _inputError = null);
          },
        ),
        if (problem != null) ...[
          const SizedBox(height: AxonSpacing.space4),
          ProblemAlert.fromApi(l10n, problem),
        ],
        const SizedBox(height: AxonSpacing.space4),
        Wrap(
          spacing: AxonSpacing.space2,
          runSpacing: AxonSpacing.space2,
          children: [
            AxonButton(
              label: inspecting ? l10n.inviteChecking : l10n.inviteCheck,
              onPressed: inspecting ? null : _submitPaste,
            ),
            AxonButton(
              label: l10n.inviteCancel,
              variant: AxonButtonVariant.ghost,
              onPressed: inspecting ? null : () => context.go(cancelTarget),
            ),
          ],
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final auth = ref.watch(authControllerProvider);
    final pending = auth is AuthPending;
    return StatusLayout(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            l10n.inviteTitle,
            style: AxonTypography.heading1.copyWith(color: tokens.ink),
          ),
          const SizedBox(height: AxonSpacing.space1),
          Text(
            l10n.inviteDescription,
            style: AxonTypography.body.copyWith(color: tokens.inkMuted),
          ),
          const SizedBox(height: AxonSpacing.space5),
          _body(context, pending),
        ],
      ),
    );
  }
}
