import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';

enum AxonButtonVariant { primary, secondary, ghost, danger }

class AxonButton extends StatefulWidget {
  const AxonButton({
    super.key,
    required this.label,
    this.onPressed,
    this.variant = AxonButtonVariant.primary,
    this.small = false,
    this.loadingLabel,
    this.icon,
    this.expand = false,
  });

  final String label;
  final VoidCallback? onPressed;
  final AxonButtonVariant variant;
  final bool small;
  final String? loadingLabel;
  final Widget? icon;
  final bool expand;

  @override
  State<AxonButton> createState() => _AxonButtonState();
}

class _AxonButtonState extends State<AxonButton> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final width = MediaQuery.sizeOf(context).width;
    final touch =
        defaultTargetPlatform == TargetPlatform.android ||
        defaultTargetPlatform == TargetPlatform.iOS ||
        width < 600;
    final height = touch ? 44.0 : (widget.small ? 28.0 : 34.0);
    final enabled = widget.onPressed != null;
    final (background, foreground, border) = switch (widget.variant) {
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
      AxonButtonVariant.danger => (
        tokens.danger,
        tokens.onAccent,
        tokens.danger,
      ),
    };
    final effectiveBackground = enabled ? background : Colors.transparent;
    final effectiveForeground = enabled ? foreground : tokens.inkFaint;
    final effectiveBorder = enabled ? border : tokens.line;
    final label = widget.loadingLabel ?? widget.label;
    final borderRadius = BorderRadius.circular(AxonRadius.sm);
    final reduced = MediaQuery.disableAnimationsOf(context);

    void activate() {
      if (enabled) widget.onPressed?.call();
    }

    return Semantics(
      button: true,
      enabled: enabled,
      label: label,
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
            onShowFocusHighlight: (value) => setState(() => _focused = value),
            child: MouseRegion(
              cursor: enabled
                  ? SystemMouseCursors.click
                  : SystemMouseCursors.basic,
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: activate,
                child: SizedBox(
                  width: widget.expand ? double.infinity : null,
                  child: AnimatedContainer(
                    duration: reduced
                        ? Duration.zero
                        : const Duration(milliseconds: 120),
                    curve: Curves.easeOut,
                    height: height,
                    foregroundDecoration: _focused
                        ? BoxDecoration(
                            borderRadius: borderRadius,
                            border: Border.all(
                              color: tokens.focus,
                              width: AxonLayout.focusWidth,
                            ),
                          )
                        : null,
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
                    child: Row(
                      mainAxisSize: widget.expand
                          ? MainAxisSize.max
                          : MainAxisSize.min,
                      mainAxisAlignment: MainAxisAlignment.center,
                      children: [
                        if (widget.icon != null) ...[
                          IconTheme(
                            data: IconThemeData(
                              color: effectiveForeground,
                              size: 16,
                            ),
                            child: widget.icon!,
                          ),
                          const SizedBox(width: AxonSpacing.space2),
                        ],
                        Text(
                          label,
                          style: AxonTypography.bodyStrong.copyWith(
                            color: effectiveForeground,
                          ),
                          overflow: TextOverflow.ellipsis,
                        ),
                      ],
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
