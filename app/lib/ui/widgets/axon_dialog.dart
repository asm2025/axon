import 'package:lucide_icons_flutter/lucide_icons.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/l10n.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import 'axon_icon_button.dart';

Future<T?> showAxonDialog<T>({
  required BuildContext context,
  required WidgetBuilder builder,
  bool dismissible = true,
}) {
  return showDialog<T>(
    context: context,
    barrierDismissible: dismissible,
    builder: builder,
  );
}

class AxonDialog extends StatelessWidget {
  const AxonDialog({
    super.key,
    required this.title,
    this.description,
    required this.child,
    this.actions,
    this.dismissible = true,
    this.maxWidth = 480,
    this.onClose,
  });

  final String title;
  final String? description;
  final Widget child;
  final List<Widget>? actions;
  final bool dismissible;
  final double maxWidth;
  final VoidCallback? onClose;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final l10n = context.l10n;
    final size = MediaQuery.sizeOf(context);
    final phone = size.width < 600;
    final inset = phone ? AxonSpacing.space4 : AxonSpacing.space5;
    final canClose = dismissible || onClose != null;
    void close() {
      if (onClose != null) {
        onClose!();
      } else {
        Navigator.of(context).pop();
      }
    }

    return PopScope(
      canPop: dismissible,
      child: Dialog(
        backgroundColor: Colors.transparent,
        elevation: 0,
        insetPadding: EdgeInsets.all(inset),
        child: ConstrainedBox(
          constraints: BoxConstraints(
            maxWidth: maxWidth,
            maxHeight: size.height - inset * 2,
          ),
          child: Container(
            decoration: BoxDecoration(
              color: tokens.surface,
              borderRadius: BorderRadius.circular(
                phone ? AxonRadius.lg : AxonRadius.md,
              ),
              border: Border.all(
                color: tokens.line,
                width: AxonLayout.hairline,
              ),
              boxShadow: [tokens.shadowFloat],
            ),
            child: SingleChildScrollView(
              padding: EdgeInsets.all(
                phone ? AxonSpacing.space4 : AxonSpacing.space5,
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
                              title,
                              style: AxonTypography.heading3.copyWith(
                                color: tokens.ink,
                              ),
                            ),
                            if (description != null) ...[
                              const SizedBox(height: AxonSpacing.space1),
                              Text(
                                description!,
                                style: AxonTypography.body.copyWith(
                                  color: tokens.inkMuted,
                                ),
                              ),
                            ],
                          ],
                        ),
                      ),
                      if (canClose) ...[
                        const SizedBox(width: AxonSpacing.space2),
                        AxonIconButton(
                          key: const ValueKey('dialog-close'),
                          icon: LucideIcons.x,
                          tooltip: l10n.commonClose,
                          onPressed: close,
                        ),
                      ],
                    ],
                  ),
                  const SizedBox(height: AxonSpacing.space4),
                  child,
                  if (actions != null && actions!.isNotEmpty) ...[
                    const SizedBox(height: AxonSpacing.space4),
                    Wrap(
                      alignment: WrapAlignment.end,
                      spacing: AxonSpacing.space2,
                      runSpacing: AxonSpacing.space2,
                      children: actions!,
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
