import 'package:material_ui/material_ui.dart';

import '../theme/tokens.g.dart';

/// The scroll container of every page inside the app shell.
///
/// The padding sits inside the scroll view so focus rings near the edge are not clipped. Each page
/// owns its scroll view instead of the shell so a change between a tall and a short page never
/// forces one page's height on the other during the transition.
class ShellPage extends StatelessWidget {
  const ShellPage({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final width = MediaQuery.sizeOf(context).width;
    final padding = width < 600
        ? const EdgeInsets.all(AxonSpacing.space4)
        : const EdgeInsets.fromLTRB(
            AxonSpacing.space6,
            AxonSpacing.space5,
            AxonSpacing.space6,
            AxonSpacing.space6,
          );
    return SingleChildScrollView(
      padding: padding,
      child: Align(
        alignment: Alignment.topLeft,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: AxonLayout.contentMax),
          child: SizedBox(width: double.infinity, child: child),
        ),
      ),
    );
  }
}
