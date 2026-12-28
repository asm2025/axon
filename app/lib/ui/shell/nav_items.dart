import 'package:lucide_icons_flutter/lucide_icons.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/generated/app_localizations.dart';

class NavItem {
  const NavItem({required this.to, required this.label, required this.icon});
  final String to;
  final String Function(AppLocalizations) label;
  final IconData icon;
}

final primaryNav = <NavItem>[
  NavItem(to: '/', label: (l) => l.shellHome, icon: LucideIcons.house),
  NavItem(
    to: '/tokens',
    label: (l) => l.shellTokens,
    icon: LucideIcons.keyRound,
  ),
  NavItem(to: '/teams', label: (l) => l.shellTeams, icon: LucideIcons.users),
];

final adminNav = <NavItem>[
  NavItem(
    to: '/admin/users',
    label: (l) => l.shellUsers,
    icon: LucideIcons.shield,
  ),
];

final profileNav = NavItem(
  to: '/profile',
  label: (l) => l.shellProfile,
  icon: LucideIcons.user,
);
