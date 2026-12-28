import 'package:material_ui/material_ui.dart';

import '../../l10n/l10n.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';

class NotFoundScreen extends StatelessWidget {
  const NotFoundScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    return Scaffold(
      backgroundColor: tokens.ground,
      body: Center(
        child: Padding(
          padding: const EdgeInsets.all(AxonSpacing.space6),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                l10n.notFoundTitle,
                style: AxonTypography.heading1.copyWith(color: tokens.ink),
              ),
              const SizedBox(height: AxonSpacing.space2),
              Text(
                l10n.notFoundBody,
                style: AxonTypography.body.copyWith(color: tokens.inkMuted),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
