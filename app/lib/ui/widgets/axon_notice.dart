import 'package:material_ui/material_ui.dart';

import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';

/// Shows a floating status notice styled as a floating design-system layer.
void showAxonNotice(BuildContext context, String message) {
  final tokens = context.axonTokens;
  ScaffoldMessenger.of(context)
    ..hideCurrentSnackBar()
    ..showSnackBar(
      SnackBar(
        behavior: SnackBarBehavior.floating,
        backgroundColor: Colors.transparent,
        elevation: 0,
        padding: EdgeInsets.zero,
        content: Container(
          padding: const EdgeInsets.symmetric(
            horizontal: AxonSpacing.space4,
            vertical: AxonSpacing.space3,
          ),
          decoration: BoxDecoration(
            color: tokens.surface,
            borderRadius: BorderRadius.circular(AxonRadius.md),
            border: Border.all(color: tokens.line, width: AxonLayout.hairline),
            boxShadow: [tokens.shadowFloat],
          ),
          child: Text(
            message,
            style: AxonTypography.body.copyWith(color: tokens.ink),
          ),
        ),
      ),
    );
}
