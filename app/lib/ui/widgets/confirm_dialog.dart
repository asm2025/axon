import 'package:material_ui/material_ui.dart';

import '../../bridge/error.dart';
import '../../l10n/l10n.dart';
import '../theme/tokens.g.dart';

import 'axon_button.dart';
import 'axon_dialog.dart';
import 'axon_input.dart';
import 'problem_alert.dart';

/// A confirmation dialog that manages its own pending state, optional exact-typed confirmation and
/// problem display. It closes itself with `true` when [onConfirm] returns `null`.
class AxonConfirmDialog extends StatefulWidget {
  const AxonConfirmDialog({
    super.key,
    required this.title,
    required this.description,
    required this.confirmLabel,
    required this.pendingLabel,
    this.variant = AxonButtonVariant.danger,
    this.confirmValue,
    this.confirmInputLabel,
    this.confirmInputPlaceholder,
    required this.onConfirm,
    this.errorExtraBuilder,
  });

  final String title;
  final String description;
  final String confirmLabel;
  final String pendingLabel;
  final AxonButtonVariant variant;
  final String? confirmValue;
  final String? confirmInputLabel;
  final String? confirmInputPlaceholder;
  final Future<ApiError?> Function() onConfirm;
  final Widget Function(ApiError error)? errorExtraBuilder;

  @override
  State<AxonConfirmDialog> createState() => _AxonConfirmDialogState();
}

class _AxonConfirmDialogState extends State<AxonConfirmDialog> {
  final _controller = TextEditingController();
  bool _pending = false;
  ApiError? _error;

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  bool get _blocked =>
      widget.confirmValue != null && _controller.text != widget.confirmValue;

  Future<void> _confirm() async {
    setState(() {
      _pending = true;
      _error = null;
    });
    final error = await widget.onConfirm();
    if (!mounted) return;
    if (error == null) {
      Navigator.of(context).pop(true);
      return;
    }
    setState(() {
      _pending = false;
      _error = error;
    });
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final error = _error;
    return AxonDialog(
      title: widget.title,
      description: widget.description,
      dismissible: !_pending,
      actions: [
        AxonButton(
          label: l10n.commonCancel,
          variant: AxonButtonVariant.secondary,
          onPressed: _pending ? null : () => Navigator.of(context).pop(false),
        ),
        AxonButton(
          label: _pending ? widget.pendingLabel : widget.confirmLabel,
          variant: widget.variant,
          onPressed: _pending || _blocked ? null : _confirm,
        ),
      ],
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          if (widget.confirmValue != null) ...[
            AxonTextField(
              label: widget.confirmInputLabel ?? '',
              controller: _controller,
              placeholder: widget.confirmInputPlaceholder,
              onChanged: (_) => setState(() {}),
            ),
            const SizedBox(height: AxonSpacing.space4),
          ],
          if (error != null) ...[
            ProblemAlert.fromApi(l10n, error),
            if (widget.errorExtraBuilder != null) ...[
              const SizedBox(height: AxonSpacing.space3),
              widget.errorExtraBuilder!(error),
            ],
            const SizedBox(height: AxonSpacing.space4),
          ],
        ],
      ),
    );
  }
}
