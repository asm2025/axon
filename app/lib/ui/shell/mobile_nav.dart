import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';
import 'package:material_ui/material_ui.dart';

import '../../bridge/api/types.dart';
import '../../l10n/l10n.dart';
import '../../services/preferences.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_logo.dart';
import '../widgets/status_badge.dart';
import '../widgets/theme_switcher.dart';
import 'nav_items.dart';

class MobileNav extends ConsumerWidget {
  const MobileNav({
    super.key,
    required this.me,
    required this.pendingCount,
    required this.location,
    required this.onSignOut,
    required this.onNavigate,
    required this.child,
  });

  final BridgeMe me;
  final int pendingCount;
  final String location;
  final VoidCallback onSignOut;
  final ValueChanged<String> onNavigate;
  final Widget child;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final env = ref.watch(appConfigProvider).env.name;
    final all = [...primaryNav, ...adminNav, profileNav];
    final current = all.firstWhere(
      (item) => item.to != '/' && location.startsWith(item.to),
      orElse: () => primaryNav.first,
    );
    return Column(
      children: [
        Container(
          decoration: BoxDecoration(
            color: tokens.ground,
            border: Border(bottom: BorderSide(color: tokens.line)),
          ),
          child: SafeArea(
            bottom: false,
            child: SizedBox(
              height: 56,
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: AxonSpacing.space3,
                ),
                child: Row(
                  children: [
                    const AxonMark(size: 28),
                    const SizedBox(width: AxonSpacing.space3),
                    Expanded(
                      child: Text(
                        current.label(l10n),
                        style: AxonTypography.bodyStrong.copyWith(
                          color: tokens.ink,
                        ),
                        overflow: TextOverflow.ellipsis,
                      ),
                    ),
                    AxonEnvChip(env: env),
                  ],
                ),
              ),
            ),
          ),
        ),
        Expanded(child: child),
        Container(
          decoration: BoxDecoration(
            color: tokens.ground,
            border: Border(top: BorderSide(color: tokens.line)),
          ),
          child: SafeArea(
            top: false,
            child: SizedBox(
              height: 64,
              child: Row(
                children: [
                  for (final item in primaryNav)
                    Expanded(
                      child: _BottomTab(
                        label: item.label(l10n),
                        icon: item.icon,
                        selected: item.to == '/'
                            ? location == '/'
                            : location == item.to ||
                                  location.startsWith('${item.to}/'),
                        onTap: () => onNavigate(item.to),
                      ),
                    ),
                  Expanded(
                    child: _BottomTab(
                      label: l10n.shellMore,
                      icon: LucideIcons.ellipsis,
                      selected: false,
                      onTap: () => _showMore(context, ref),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ],
    );
  }

  void _showMore(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final isAdmin = me.user.role == UserRole.admin;
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: tokens.surface,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(
          top: Radius.circular(AxonRadius.lg),
        ),
      ),
      builder: (sheetContext) {
        void closeAndGo(String path) {
          Navigator.of(sheetContext).pop();
          onNavigate(path);
        }

        return SafeArea(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(
              AxonSpacing.space4,
              AxonSpacing.space4,
              AxonSpacing.space4,
              AxonSpacing.space4,
            ),
            child: SingleChildScrollView(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    children: [
                      Text(
                        l10n.shellMore,
                        style: AxonTypography.heading2.copyWith(
                          color: tokens.ink,
                        ),
                      ),
                      const Spacer(),
                      Tooltip(
                        message: l10n.shellCloseMenu,
                        child: IconButton(
                          constraints: const BoxConstraints(
                            minWidth: 44,
                            minHeight: 44,
                          ),
                          onPressed: () => Navigator.of(sheetContext).pop(),
                          icon: const Icon(LucideIcons.x, size: 20),
                          color: tokens.inkMuted,
                          tooltip: l10n.shellCloseMenu,
                        ),
                      ),
                    ],
                  ),
                  if (isAdmin) ...[
                    const SizedBox(height: AxonSpacing.space3),
                    Semantics(
                      container: true,
                      label: l10n.shellAdminNavigation,
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          Padding(
                            padding: const EdgeInsets.symmetric(
                              horizontal: AxonSpacing.space3,
                            ),
                            child: Text(
                              l10n.shellAdminNavigation.toUpperCase(),
                              style: AxonTypography.eyebrow.copyWith(
                                color: tokens.inkMuted,
                              ),
                            ),
                          ),
                          for (final item in adminNav)
                            _SheetRow(
                              label: item.label(l10n),
                              icon: item.icon,
                              badge:
                                  item.to == '/admin/users' && pendingCount > 0
                                  ? pendingCount
                                  : null,
                              onTap: () => closeAndGo(item.to),
                            ),
                        ],
                      ),
                    ),
                  ],
                  const SizedBox(height: AxonSpacing.space3),
                  Divider(color: tokens.line, height: 1),
                  _SheetRow(
                    label: l10n.shellProfile,
                    icon: LucideIcons.user,
                    onTap: () => closeAndGo('/profile'),
                  ),
                  Divider(color: tokens.line, height: 1),
                  const SizedBox(height: AxonSpacing.space3),
                  const ThemeSwitcher(variant: ThemeSwitcherVariant.labeled),
                  const SizedBox(height: AxonSpacing.space3),
                  Divider(color: tokens.line, height: 1),
                  _SheetRow(
                    label: l10n.authSignOut,
                    icon: LucideIcons.logOut,
                    onTap: () {
                      Navigator.of(sheetContext).pop();
                      onSignOut();
                    },
                  ),
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

class _BottomTab extends StatelessWidget {
  const _BottomTab({
    required this.label,
    required this.icon,
    required this.selected,
    required this.onTap,
  });
  final String label;
  final IconData icon;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    return Semantics(
      button: true,
      selected: selected,
      label: label,
      child: Material(
        color: Colors.transparent,
        child: InkWell(
          onTap: onTap,
          child: SizedBox(
            height: 64,
            child: Column(
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                Icon(
                  icon,
                  size: 20,
                  color: selected ? tokens.accent : tokens.inkMuted,
                ),
                const SizedBox(height: 2),
                Text(
                  label,
                  style: const TextStyle(fontSize: 11, height: 16 / 11)
                      .copyWith(
                        color: selected ? tokens.ink : tokens.inkMuted,
                        fontFamily: AxonFonts.sans,
                      ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _SheetRow extends StatelessWidget {
  const _SheetRow({
    required this.label,
    required this.icon,
    required this.onTap,
    this.badge,
  });
  final String label;
  final IconData icon;
  final VoidCallback onTap;
  final int? badge;

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final l10n = context.l10n;
    final semantic = badge == null
        ? label
        : l10n.shellUsersPending(label, '$badge');
    return Semantics(
      button: true,
      label: semantic,
      child: Material(
        color: Colors.transparent,
        child: InkWell(
          onTap: onTap,
          child: Container(
            constraints: const BoxConstraints(minHeight: 48),
            padding: const EdgeInsets.symmetric(
              horizontal: AxonSpacing.space3,
              vertical: AxonSpacing.space2,
            ),
            child: Row(
              children: [
                Icon(icon, size: 20, color: tokens.inkMuted),
                const SizedBox(width: AxonSpacing.space3),
                Expanded(
                  child: Text(
                    label,
                    style: AxonTypography.body.copyWith(color: tokens.ink),
                  ),
                ),
                if (badge != null)
                  Text(
                    '$badge',
                    style: tabularNumbers(AxonTypography.labelMono)
                        .copyWith(color: tokens.ink),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
