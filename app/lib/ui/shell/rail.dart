import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../bridge/api/types.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import 'sidebar.dart';

class SidebarRail extends ConsumerWidget {
  const SidebarRail({
    super.key,
    required this.me,
    required this.pendingCount,
    required this.location,
    required this.onSignOut,
    required this.onNavigate,
  });

  final BridgeMe me;
  final int pendingCount;
  final String location;
  final VoidCallback onSignOut;
  final ValueChanged<String> onNavigate;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final tokens = context.axonTokens;
    return Container(
      width: AxonLayout.railWidth,
      decoration: BoxDecoration(
        color: tokens.ground,
        border: Border(right: BorderSide(color: tokens.line)),
      ),
      child: SidebarContent(
        me: me,
        pendingCount: pendingCount,
        location: location,
        onSignOut: onSignOut,
        onNavigate: onNavigate,
        rail: true,
      ),
    );
  }
}
