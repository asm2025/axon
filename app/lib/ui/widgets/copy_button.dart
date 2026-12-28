import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/l10n.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import 'axon_button.dart';

typedef ClipboardWriter = Future<void> Function(String text);

Future<void> _defaultWriteClipboard(String text) =>
    Clipboard.setData(ClipboardData(text: text));

enum _CopyStatus { idle, copied, failed }

class AxonCopyButton extends StatefulWidget {
  const AxonCopyButton({
    super.key,
    required this.value,
    this.label,
    this.small = false,
    this.variant = AxonButtonVariant.secondary,
    this.writeClipboard,
  });

  final String value;
  final String? label;
  final bool small;
  final AxonButtonVariant variant;
  final ClipboardWriter? writeClipboard;

  @override
  State<AxonCopyButton> createState() => _AxonCopyButtonState();
}

class _AxonCopyButtonState extends State<AxonCopyButton> {
  _CopyStatus _status = _CopyStatus.idle;
  Timer? _resetTimer;

  @override
  void dispose() {
    _resetTimer?.cancel();
    super.dispose();
  }

  Future<void> _copy() async {
    _resetTimer?.cancel();
    try {
      await (widget.writeClipboard ?? _defaultWriteClipboard)(widget.value);
      if (!mounted) return;
      setState(() => _status = _CopyStatus.copied);
    } catch (_) {
      if (!mounted) return;
      setState(() => _status = _CopyStatus.failed);
    }
    _resetTimer = Timer(const Duration(seconds: 3), () {
      if (mounted) setState(() => _status = _CopyStatus.idle);
    });
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final statusText = switch (_status) {
      _CopyStatus.idle => null,
      _CopyStatus.copied => l10n.commonCopied,
      _CopyStatus.failed => l10n.commonCopyFailed,
    };
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        AxonButton(
          label: widget.label ?? l10n.commonCopy,
          variant: widget.variant,
          small: widget.small,
          onPressed: _copy,
        ),
        if (statusText != null) ...[
          const SizedBox(width: AxonSpacing.space2),
          Semantics(
            liveRegion: true,
            child: Text(
              statusText,
              style: AxonTypography.caption.copyWith(
                color: _status == _CopyStatus.failed
                    ? tokens.danger
                    : tokens.inkMuted,
              ),
            ),
          ),
        ],
      ],
    );
  }
}
