import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../auth/auth_state.dart';
import '../../l10n/l10n.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_button.dart';
import '../widgets/problem_alert.dart';
import 'sign_in_screen.dart';
import 'status_layout.dart';

class BootstrapLoadingScreen extends StatelessWidget {
  const BootstrapLoadingScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    return StatusLayout(
      child: Column(
        children: [
          const SizedBox(height: AxonSpacing.space6),
          Text(
            l10n.authCheckingSession,
            style: AxonTypography.body.copyWith(
              color: context.axonTokens.inkMuted,
            ),
          ),
        ],
      ),
    );
  }
}

class BootstrapErrorScreen extends ConsumerWidget {
  const BootstrapErrorScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final state = ref.watch(authControllerProvider);
    final signOutFailed = state is AuthSignOutError;
    final error = switch (state) {
      AuthBootstrapError(:final error) => error,
      AuthSignOutError(:final error) => error,
      _ => null,
    };
    return StatusLayout(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            signOutFailed
                ? l10n.authSignOutErrorTitle
                : l10n.bootstrapErrorTitle,
            style: AxonTypography.heading1.copyWith(color: tokens.ink),
          ),
          const SizedBox(height: AxonSpacing.space1),
          Text(
            signOutFailed ? l10n.authSignOutErrorBody : l10n.bootstrapErrorBody,
            style: AxonTypography.body.copyWith(color: tokens.inkMuted),
          ),
          if (error != null) ...[
            const SizedBox(height: AxonSpacing.space4),
            ProblemAlert.fromApi(l10n, error),
          ],
          const SizedBox(height: AxonSpacing.space5),
          Wrap(
            spacing: AxonSpacing.space2,
            runSpacing: AxonSpacing.space2,
            children: [
              AxonButton(
                label: l10n.commonRetry,
                onPressed: () {
                  final controller = ref.read(authControllerProvider.notifier);
                  if (signOutFailed) {
                    controller.retrySignOut();
                  } else {
                    controller.retryBootstrap();
                  }
                },
              ),
              AxonButton(
                label: l10n.authChangeServerUrl,
                variant: AxonButtonVariant.secondary,
                onPressed: () => showChangeServerDialog(context, ref),
              ),
            ],
          ),
        ],
      ),
    );
  }
}
