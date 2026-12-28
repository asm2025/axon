import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import 'focus_ring.dart';

enum AxonButtonVariant { primary, secondary, ghost, ghostDanger, danger }

class AxonButton extends StatelessWidget {
  const AxonButton({
    super.key,
    required this.label,
    this.onPressed,
    this.variant = AxonButtonVariant.primary,
    this.small = false,
    this.loadingLabel,
    this.icon,
    this.expand = false,
    this.selected,
  });

  final String label;
  final VoidCallback? onPressed;
  final AxonButtonVariant variant;
  final bool small;
  final String? loadingLabel;
  final Widget? icon;
  final bool expand;
  final bool? selected;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final touch = isTouchLayout(context);
    final height = touch ? 44.0 : (small ? 28.0 : 34.0);
    final enabled = onPressed != null;
    final (background, foreground, border) = switch (variant) {
      AxonButtonVariant.primary => (
        tokens.accent,
        tokens.onAccent,
        tokens.accent,
      ),
      AxonButtonVariant.secondary => (tokens.raised, tokens.ink, tokens.line),
      AxonButtonVariant.ghost => (
        Colors.transparent,
        tokens.ink,
        Colors.transparent,
      ),
      AxonButtonVariant.ghostDanger => (
        Colors.transparent,
        tokens.danger,
        Colors.transparent,
      ),
      AxonButtonVariant.danger => (
        tokens.danger,
        tokens.onAccent,
        tokens.danger,
      ),
    };
    final effectiveBackground = enabled ? background : Colors.transparent;
    final effectiveForeground = enabled ? foreground : tokens.inkFaint;
    final effectiveBorder = enabled ? border : tokens.line;
    final label = loadingLabel ?? this.label;
    final borderRadius = BorderRadius.circular(AxonRadius.sm);
    final reduced = MediaQuery.disableAnimationsOf(context);

    void activate() {
      if (enabled) onPressed?.call();
    }

    return Semantics(
      button: true,
      enabled: enabled,
      selected: selected,
      label: label,
      child: AxonFocusRing(
        child: Shortcuts(
          shortcuts: const <ShortcutActivator, Intent>{
            SingleActivator(LogicalKeyboardKey.enter): ActivateIntent(),
            SingleActivator(LogicalKeyboardKey.space): ActivateIntent(),
          },
          child: Actions(
            actions: <Type, Action<Intent>>{
              ActivateIntent: CallbackAction<ActivateIntent>(
                onInvoke: (_) {
                  activate();
                  return null;
                },
              ),
            },
            child: FocusableActionDetector(
              enabled: enabled,
              child: MouseRegion(
                cursor: enabled
                    ? SystemMouseCursors.click
                    : SystemMouseCursors.basic,
                child: GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTap: activate,
                  child: SizedBox(
                    width: expand ? double.infinity : null,
                    child: AnimatedContainer(
                      duration: reduced
                          ? Duration.zero
                          : const Duration(milliseconds: 120),
                      curve: Curves.easeOut,
                      height: height,
                      decoration: BoxDecoration(
                        color: effectiveBackground,
                        borderRadius: borderRadius,
                        border: Border.all(
                          color: effectiveBorder,
                          width: AxonLayout.hairline,
                        ),
                      ),
                      padding: const EdgeInsets.symmetric(
                        horizontal: AxonSpacing.space3,
                      ),
                      child: ExcludeSemantics(
                        child: LayoutBuilder(
                          builder: (context, constraints) {
                            final name = Text(
                              label,
                              style: AxonTypography.bodyStrong.copyWith(
                                color: effectiveForeground,
                              ),
                              overflow: TextOverflow.ellipsis,
                              softWrap: false,
                            );
                            return Row(
                              mainAxisSize: expand
                                  ? MainAxisSize.max
                                  : MainAxisSize.min,
                              mainAxisAlignment: MainAxisAlignment.center,
                              children: [
                                if (icon != null) ...[
                                  IconTheme(
                                    data: IconThemeData(
                                      color: effectiveForeground,
                                      size: 16,
                                    ),
                                    child: icon!,
                                  ),
                                  const SizedBox(width: AxonSpacing.space2),
                                ],
                                if (constraints.maxWidth.isFinite)
                                  Flexible(fit: FlexFit.loose, child: name)
                                else
                                  name,
                              ],
                            );
                          },
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}
