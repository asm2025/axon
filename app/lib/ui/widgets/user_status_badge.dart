import 'package:material_ui/material_ui.dart';

import '../../bridge/api/types.dart';
import '../../l10n/l10n.dart';
import 'status_badge.dart';

class UserStatusBadge extends StatelessWidget {
  const UserStatusBadge({super.key, required this.status});

  final UserStatus status;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final (visual, label) = switch (status) {
      UserStatus.active => (AxonStatus.ok, l10n.statusActive),
      UserStatus.pending => (AxonStatus.idle, l10n.statusPending),
      UserStatus.disabled => (AxonStatus.idle, l10n.statusDisabled),
      UserStatus.unknown => (AxonStatus.idle, l10n.statusUnknown),
    };
    return AxonStatusBadge(status: visual, label: label);
  }
}
