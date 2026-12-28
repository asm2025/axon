import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/generated/app_localizations.dart';
import '../theme/axon_theme.dart';
import '../theme/theme_controller.dart';
import '../theme/tokens.g.dart';
import 'focus_ring.dart';

enum ThemeSwitcherVariant { compact, labeled }

class ThemeSwitcher extends ConsumerWidget {
  const ThemeSwitcher({super.key, this.variant = ThemeSwitcherVariant.compact});
  final ThemeSwitcherVariant variant;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context)!;
    final mode = ref.watch(themeControllerProvider);
    final tokens = context.axonTokens;
    final options = <(ThemeMode, String, IconData)>[
      (ThemeMode.system, l10n.themeSystem, LucideIcons.monitor),
      (ThemeMode.light, l10n.themeLight, LucideIcons.sun),
      (ThemeMode.dark, l10n.themeDark, LucideIcons.moon),
    ];
    return Semantics(
      label: l10n.themeLabel,
      container: true,
      child: Container(
        decoration: BoxDecoration(
          color: tokens.ground,
          borderRadius: BorderRadius.circular(AxonRadius.sm),
          border: Border.all(color: tokens.line, width: AxonLayout.hairline),
        ),
        padding: const EdgeInsets.all(2),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          // Room for a segment's focus ring, which a selected neighbor would paint over.
          spacing: 1 + AxonLayout.focusWidth,
          children: [
            for (final (themeMode, label, icon) in options)
              _ThemeSegment(
                label: label,
                icon: icon,
                selected: mode == themeMode,
                labeled: variant == ThemeSwitcherVariant.labeled,
                onTap: () => ref
                    .read(themeControllerProvider.notifier)
                    .setMode(themeMode),
              ),
          ],
        ),
      ),
    );
  }
}

class _ThemeSegment extends StatelessWidget {
  const _ThemeSegment({
    required this.label,
    required this.icon,
    required this.selected,
    required this.labeled,
    required this.onTap,
  });

  final String label;
  final IconData icon;
  final bool selected;
  final bool labeled;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final minHeight = isTouchLayout(context) ? 44.0 : 36.0;
    final content = Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(icon, size: 16, color: selected ? tokens.ink : tokens.inkMuted),
        if (labeled) ...[
          const SizedBox(width: AxonSpacing.space1),
          Text(
            label,
            style: AxonTypography.caption.copyWith(
              color: selected ? tokens.ink : tokens.inkMuted,
            ),
          ),
        ],
      ],
    );
    final button = Semantics(
      button: true,
      selected: selected,
      label: label,
      child: Tooltip(
        message: label,
        excludeFromSemantics: true,
        child: Material(
          color: Colors.transparent,
          child: AxonFocusRing(
            radius: AxonRadius.xs,
            offset: 1,
            child: InkWell(
              onTap: onTap,
              borderRadius: BorderRadius.circular(AxonRadius.xs),
              child: Container(
                constraints: BoxConstraints(minWidth: 44, minHeight: minHeight),
                padding: EdgeInsets.symmetric(
                  horizontal: labeled ? AxonSpacing.space2 : AxonSpacing.space2,
                  vertical: AxonSpacing.space1,
                ),
                decoration: BoxDecoration(
                  color: selected ? tokens.raised : Colors.transparent,
                  borderRadius: BorderRadius.circular(AxonRadius.xs),
                  border: Border.all(
                    color: selected ? tokens.lineStrong : Colors.transparent,
                    width: AxonLayout.hairline,
                  ),
                ),
                alignment: Alignment.center,
                child: ExcludeSemantics(child: content),
              ),
            ),
          ),
        ),
      ),
    );
    return button;
  }
}
