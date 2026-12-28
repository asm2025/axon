import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';

/// Draws the design system's focus ring around [child] while a control in it has keyboard focus.
///
/// The ring is painted outside the child's bounds. A child that fills a clipped area, such as a
/// row of a sheet, uses [AxonFocusRing.inset] to keep the ring inside its bounds.
class AxonFocusRing extends StatefulWidget {
  const AxonFocusRing({
    super.key,
    this.radius = AxonRadius.sm,
    this.offset = AxonLayout.focusWidth,
    required this.child,
  });

  const AxonFocusRing.inset({
    super.key,
    this.radius = AxonRadius.sm,
    required this.child,
  }) : offset = -AxonLayout.focusWidth;

  /// The corner radius of [child].
  final double radius;

  /// The gap between the child's edge and the ring.
  final double offset;
  final Widget child;

  @override
  State<AxonFocusRing> createState() => _AxonFocusRingState();
}

class _AxonFocusRingState extends State<AxonFocusRing> {
  bool _focused = false;

  @override
  void initState() {
    super.initState();
    FocusManager.instance.addHighlightModeListener(_onHighlightMode);
  }

  @override
  void dispose() {
    FocusManager.instance.removeHighlightModeListener(_onHighlightMode);
    super.dispose();
  }

  void _onHighlightMode(FocusHighlightMode mode) {
    if (_focused) setState(() {});
  }

  @override
  Widget build(BuildContext context) {
    final visible =
        _focused &&
        FocusManager.instance.highlightMode == FocusHighlightMode.traditional;
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      includeSemantics: false,
      onFocusChange: (value) => setState(() => _focused = value),
      child: CustomPaint(
        foregroundPainter: visible
            ? AxonFocusRingPainter(
                color: context.axonTokens.focus,
                radius: widget.radius,
                offset: widget.offset,
              )
            : null,
        child: widget.child,
      ),
    );
  }
}

class AxonFocusRingPainter extends CustomPainter {
  const AxonFocusRingPainter({
    required this.color,
    required this.radius,
    required this.offset,
  });

  final Color color;
  final double radius;
  final double offset;

  @override
  void paint(Canvas canvas, Size size) {
    // The stroke is centered on its path.
    final distance = offset + AxonLayout.focusWidth / 2;
    canvas.drawRRect(
      RRect.fromRectAndRadius(
        (Offset.zero & size).inflate(distance),
        Radius.circular(math.max(0, radius + distance)),
      ),
      Paint()
        ..color = color
        ..style = PaintingStyle.stroke
        ..strokeWidth = AxonLayout.focusWidth,
    );
  }

  @override
  bool shouldRepaint(AxonFocusRingPainter oldDelegate) =>
      color != oldDelegate.color ||
      radius != oldDelegate.radius ||
      offset != oldDelegate.offset;
}
