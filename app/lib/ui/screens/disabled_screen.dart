import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../auth/auth_state.dart';
import '../../l10n/l10n.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_button.dart';
import '../widgets/problem_alert.dart';
import 'status_layout.dart';

class DisabledScreen extends ConsumerWidget {
  const DisabledScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final state = ref.watch(authControllerProvider);
    final error = state is AuthDisabled ? state.error : null;
    return StatusLayout(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            l10n.disabledTitle,
            style: AxonTypography.heading1.copyWith(color: tokens.ink),
          ),
          const SizedBox(height: AxonSpacing.space4),
          if (error != null) ProblemAlert.fromApi(l10n, error),
          if (error == null)
            Text(
              l10n.disabledBody,
              style: AxonTypography.body.copyWith(color: tokens.inkMuted),
            ),
          const SizedBox(height: AxonSpacing.space5),
          Align(
            alignment: Alignment.centerLeft,
            child: AxonButton(
              label: l10n.authSignOut,
              variant: AxonButtonVariant.secondary,
              onPressed: () =>
                  ref.read(authControllerProvider.notifier).signOut(),
            ),
          ),
        ],
      ),
    );
  }
}
