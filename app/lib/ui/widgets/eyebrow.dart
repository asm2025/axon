import 'package:material_ui/material_ui.dart';

import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';

/// A muted uppercase section title or column header.
class AxonEyebrow extends StatelessWidget {
  const AxonEyebrow(this.text, {super.key, this.align});

  final String text;
  final TextAlign? align;

  @override
  Widget build(BuildContext context) => Text(
    text.toUpperCase(),
    textAlign: align,
    style: AxonTypography.eyebrow.copyWith(color: context.axonTokens.inkMuted),
  );
}
