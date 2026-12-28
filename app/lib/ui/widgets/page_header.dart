import 'package:material_ui/material_ui.dart';

import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';

class AxonPageHeader extends StatelessWidget {
  const AxonPageHeader({
    super.key,
    this.eyebrow,
    required this.title,
    this.description,
    this.actions,
  });

  final String? eyebrow;
  final String title;
  final String? description;
  final List<Widget>? actions;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final heading = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (eyebrow != null) ...[
          Text(
            eyebrow!.toUpperCase(),
            style: AxonTypography.eyebrow.copyWith(color: tokens.inkMuted),
          ),
          const SizedBox(height: AxonSpacing.space1),
        ],
        Text(
          title,
          style: AxonTypography.heading1.copyWith(color: tokens.ink),
          softWrap: true,
        ),
        if (description != null) ...[
          const SizedBox(height: AxonSpacing.space1),
          Text(
            description!,
            style: AxonTypography.body.copyWith(color: tokens.inkMuted),
          ),
        ],
      ],
    );
    if (actions == null || actions!.isEmpty) return heading;
    final actionRow = Wrap(
      spacing: AxonSpacing.space2,
      runSpacing: AxonSpacing.space2,
      children: actions!,
    );
    return LayoutBuilder(
      builder: (context, constraints) {
        if (constraints.maxWidth < 600) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              heading,
              const SizedBox(height: AxonSpacing.space3),
              actionRow,
            ],
          );
        }
        return Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Expanded(flex: 3, child: heading),
            const SizedBox(width: AxonSpacing.space4),
            Flexible(
              flex: 2,
              child: Align(alignment: Alignment.topRight, child: actionRow),
            ),
          ],
        );
      },
    );
  }
}
