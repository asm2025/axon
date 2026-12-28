import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../services/preferences.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_logo.dart';
import '../widgets/status_badge.dart';
import '../widgets/theme_switcher.dart';

class StatusLayout extends ConsumerWidget {
  const StatusLayout({super.key, this.logo = true, required this.child});
  final bool logo;
  final Widget child;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final tokens = context.axonTokens;
    final env = ref.watch(appConfigProvider).env.name;
    return Scaffold(
      backgroundColor: tokens.ground,
      body: SafeArea(
        child: Column(
          children: [
            Padding(
              padding: const EdgeInsets.symmetric(
                horizontal: AxonSpacing.space4,
                vertical: AxonSpacing.space4,
              ),
              child: logo
                  ? Wrap(
                      alignment: WrapAlignment.spaceBetween,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      spacing: AxonSpacing.space2,
                      runSpacing: AxonSpacing.space2,
                      children: [
                        const AxonLockup(height: 32),
                        Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            AxonEnvChip(env: env),
                            const SizedBox(width: AxonSpacing.space2),
                            const ThemeSwitcher(),
                          ],
                        ),
                      ],
                    )
                  : Row(
                      mainAxisAlignment: MainAxisAlignment.end,
                      children: [
                        AxonEnvChip(env: env),
                        const SizedBox(width: AxonSpacing.space2),
                        const ThemeSwitcher(),
                      ],
                    ),
            ),
            Expanded(
              child: SingleChildScrollView(
                padding: const EdgeInsets.symmetric(
                  horizontal: AxonSpacing.space4,
                  vertical: AxonSpacing.space5,
                ),
                child: Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 420),
                    child: child,
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
