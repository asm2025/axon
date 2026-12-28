import 'package:material_ui/material_ui.dart';

import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import 'focus_ring.dart';

/// A square icon-only button. Touch layouts use a 44 px target whatever [size] says.
class AxonIconButton extends StatelessWidget {
  const AxonIconButton({
    super.key,
    required this.icon,
    required this.tooltip,
    required this.onPressed,
    this.size = 32,
    this.iconSize = 16,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback? onPressed;
  final double size;
  final double iconSize;

  @override
  Widget build(BuildContext context) {
    final side = isTouchLayout(context) ? 44.0 : size;
    return AxonFocusRing(
      child: IconButton(
        constraints: BoxConstraints.tightFor(width: side, height: side),
        padding: EdgeInsets.zero,
        style: IconButton.styleFrom(
          tapTargetSize: MaterialTapTargetSize.shrinkWrap,
          minimumSize: Size.square(side),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(AxonRadius.sm),
          ),
        ),
        iconSize: iconSize,
        onPressed: onPressed,
        icon: Icon(icon),
        tooltip: tooltip,
        color: context.axonTokens.inkMuted,
      ),
    );
  }
}
