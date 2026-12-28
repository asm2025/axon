import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../../l10n/l10n.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import 'axon_button.dart';

class AxonPagination extends StatelessWidget {
  const AxonPagination({
    super.key,
    required this.page,
    required this.pageSize,
    required this.total,
    required this.onPageChange,
  });

  final int page;
  final int pageSize;
  final int total;
  final ValueChanged<int> onPageChange;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final lastPage = math.max(1, (total / pageSize).ceil());
    if (page > lastPage) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        onPageChange(lastPage);
      });
      return const SizedBox.shrink();
    }
    if (total <= pageSize && page == 1) {
      return const SizedBox.shrink();
    }
    final start = (page - 1) * pageSize + 1;
    final end = math.min(page * pageSize, total);
    return Wrap(
      alignment: WrapAlignment.spaceBetween,
      crossAxisAlignment: WrapCrossAlignment.center,
      spacing: AxonSpacing.space3,
      runSpacing: AxonSpacing.space2,
      children: [
        Text(
          l10n.commonShowingRange('$start', '$end', '$total'),
          style: tabularNumbers(
            AxonTypography.metric,
          ).copyWith(color: tokens.inkMuted),
        ),
        Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            AxonButton(
              label: l10n.commonPrevious,
              variant: AxonButtonVariant.ghost,
              small: true,
              onPressed: page <= 1 ? null : () => onPageChange(page - 1),
            ),
            const SizedBox(width: AxonSpacing.space2),
            AxonButton(
              label: l10n.commonNext,
              variant: AxonButtonVariant.ghost,
              small: true,
              onPressed: page >= lastPage ? null : () => onPageChange(page + 1),
            ),
          ],
        ),
      ],
    );
  }
}
