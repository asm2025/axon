import 'package:material_ui/material_ui.dart';

import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';

/// A surface panel on tablet and desktop, or a full-width hairline section on phones.
class AxonSurfacePanel extends StatelessWidget {
  const AxonSurfacePanel({super.key, required this.child, this.padding});

  final Widget child;
  final EdgeInsetsGeometry? padding;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final phone = MediaQuery.sizeOf(context).width < 600;
    final content = padding != null
        ? Padding(padding: padding!, child: child)
        : child;
    if (phone) {
      return Container(
        width: double.infinity,
        decoration: BoxDecoration(
          border: Border(
            top: BorderSide(color: tokens.line, width: AxonLayout.hairline),
            bottom: BorderSide(color: tokens.line, width: AxonLayout.hairline),
          ),
        ),
        child: content,
      );
    }
    return Container(
      width: double.infinity,
      decoration: BoxDecoration(
        color: tokens.surface,
        borderRadius: BorderRadius.circular(AxonRadius.md),
        border: Border.all(color: tokens.line, width: AxonLayout.hairline),
      ),
      child: content,
    );
  }
}

/// Label and value rows separated by hairlines.
class AxonKeyValueList extends StatelessWidget {
  const AxonKeyValueList({super.key, required this.rows});

  final List<({String label, Widget value})> rows;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final horizontal = MediaQuery.sizeOf(context).width < 600
        ? 0.0
        : AxonSpacing.space4;
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        for (var i = 0; i < rows.length; i++) ...[
          Padding(
            padding: EdgeInsets.symmetric(
              horizontal: horizontal,
              vertical: AxonSpacing.space3,
            ),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  flex: 2,
                  child: Padding(
                    padding: const EdgeInsets.only(right: AxonSpacing.space3),
                    child: Text(
                      rows[i].label.toUpperCase(),
                      style: AxonTypography.eyebrow.copyWith(
                        color: tokens.inkMuted,
                      ),
                    ),
                  ),
                ),
                Expanded(
                  flex: 3,
                  child: Align(
                    alignment: Alignment.topRight,
                    child: rows[i].value,
                  ),
                ),
              ],
            ),
          ),
          if (i < rows.length - 1) Divider(color: tokens.line, height: 1),
        ],
      ],
    );
  }
}
