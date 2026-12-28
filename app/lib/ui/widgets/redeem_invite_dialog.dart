import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../bridge/api/types.dart';
import '../../l10n/l10n.dart';
import '../../services/axon_bridge.dart';
import '../../utils/format.dart';
import '../../utils/invite.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import 'axon_button.dart';
import 'axon_dialog.dart';
import 'axon_input.dart';
import 'invite_redemption_controller.dart';
import 'problem_alert.dart';

/// Opens the paste-an-invite dialog and returns the joined membership, or `null` when canceled.
Future<BridgeTeamMembership?> showRedeemInviteDialog(
  BuildContext context,
  WidgetRef ref,
) {
  return showAxonDialog<BridgeTeamMembership>(
    context: context,
    builder: (_) => const _RedeemInviteDialog(),
  );
}

class _RedeemInviteDialog extends ConsumerStatefulWidget {
  const _RedeemInviteDialog();

  @override
  ConsumerState<_RedeemInviteDialog> createState() =>
      _RedeemInviteDialogState();
}

class _RedeemInviteDialogState extends ConsumerState<_RedeemInviteDialog> {
  late final InviteRedemptionController _flow;
  final _rawController = TextEditingController();
  String? _inputError;

  @override
  void initState() {
    super.initState();
    _flow = InviteRedemptionController(
      bridge: ref.read(bridgeProvider),
      controller: ref.read(authControllerProvider.notifier),
    )..addListener(_onFlow);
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

  Future<void> _submitCheck() async {
    final code = extractInviteCode(_rawController.text);
    if (code.isEmpty) {
      setState(() => _inputError = context.l10n.inviteCodeError);
      return;
    }
    setState(() => _inputError = null);
    await _flow.inspect(code);
  }

  Future<void> _join() async {
    final joined = await _flow.join();
    if (!mounted || joined == null) return;
    Navigator.of(context).pop(joined);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final preview = _flow.preview;
    final problem = _flow.problem;
    if (preview != null) {
      final joining = _flow.phase == InviteRedemptionPhase.joining;
      return AxonDialog(
        title: l10n.inviteConfirmTitle,
        description: l10n.inviteExpires(formatDateTime(preview.expiresAt)),
        dismissible: !joining,
        actions: [
          AxonButton(
            label: l10n.inviteCancel,
            variant: AxonButtonVariant.secondary,
            onPressed: joining ? null : () => Navigator.of(context).pop(),
          ),
          AxonButton(
            label: joining ? l10n.inviteJoining : l10n.inviteJoin,
            onPressed: joining ? null : _join,
          ),
        ],
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              preview.teamName,
              style: AxonTypography.heading2.copyWith(color: tokens.ink),
            ),
            if (problem != null) ...[
              const SizedBox(height: AxonSpacing.space4),
              ProblemAlert.fromApi(l10n, problem),
            ],
          ],
        ),
      );
    }

    final inspecting = _flow.phase == InviteRedemptionPhase.inspecting;
    return AxonDialog(
      title: l10n.inviteTitle,
      description: l10n.inviteDialogDescription,
      actions: [
        AxonButton(
          label: l10n.inviteCancel,
          variant: AxonButtonVariant.secondary,
          onPressed: () => Navigator.of(context).pop(),
        ),
        AxonButton(
          label: inspecting ? l10n.inviteChecking : l10n.inviteCheck,
          onPressed: inspecting ? null : _submitCheck,
        ),
      ],
      child: Column(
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
              if (_inputError != null) {
                setState(() => _inputError = null);
              }
            },
          ),
          if (problem != null) ...[
            const SizedBox(height: AxonSpacing.space4),
            ProblemAlert.fromApi(l10n, problem),
          ],
        ],
      ),
    );
  }
}
