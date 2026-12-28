import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import 'focus_ring.dart';

/// An inline text link with the design system's focus ring, hover cursor and touch target.
class AxonLink extends StatelessWidget {
  const AxonLink({
    super.key,
    required this.label,
    required this.onTap,
    this.style,
    this.icon,
    this.underline = true,
    this.expand = false,
  });

  final String label;
  final VoidCallback? onTap;
  final TextStyle? style;
  final IconData? icon;
  final bool underline;
  final bool expand;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final touch = isTouchLayout(context);
    final enabled = onTap != null;
    final base = style ?? AxonTypography.body;
    final color = enabled ? (base.color ?? tokens.ink) : tokens.inkFaint;
    final textStyle = base.copyWith(
      color: color,
      decoration: underline ? TextDecoration.underline : null,
      decorationColor: color,
      decorationThickness: 1,
    );
    void activate() {
      if (enabled) onTap?.call();
    }

    final iconWidget = icon == null
        ? null
        : Icon(icon, size: 16, color: tokens.inkMuted);
    final content = expand
        ? Row(
            mainAxisSize: MainAxisSize.max,
            children: [
              Expanded(child: Text(label, style: textStyle)),
              if (iconWidget != null) ...[
                const SizedBox(width: AxonSpacing.space2),
                iconWidget,
              ],
            ],
          )
        : Wrap(
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: AxonSpacing.space1,
            children: [
              Text(label, style: textStyle),
              ?iconWidget,
            ],
          );

    return Semantics(
      button: true,
      enabled: enabled,
      label: label,
      child: AxonFocusRing(
        radius: AxonRadius.xs,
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
              mouseCursor: enabled
                  ? SystemMouseCursors.click
                  : SystemMouseCursors.basic,
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: activate,
                child: ConstrainedBox(
                  constraints: BoxConstraints(
                    minHeight: touch ? 44 : 0,
                    minWidth: touch ? 44 : 0,
                  ),
                  child: Padding(
                    padding: expand
                        ? const EdgeInsets.symmetric(
                            vertical: AxonSpacing.space2,
                          )
                        : EdgeInsets.zero,
                    child: ExcludeSemantics(child: content),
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
