import 'package:flutter/services.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../bridge/api/types.dart';
import '../../l10n/l10n.dart';
import '../../services/preferences.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_icon_button.dart';
import '../widgets/axon_logo.dart';
import '../widgets/focus_ring.dart';
import '../widgets/status_badge.dart';
import 'nav_items.dart';

class SidebarResizeHandle extends StatefulWidget {
  const SidebarResizeHandle({
    required this.width,
    required this.onChanged,
    required this.onReset,
  }) : super(key: const ValueKey('sidebar-resize-handle'));

  final double width;
  final ValueChanged<double> onChanged;
  final VoidCallback onReset;

  @override
  State<SidebarResizeHandle> createState() => _SidebarResizeHandleState();
}

class _SidebarResizeHandleState extends State<SidebarResizeHandle> {
  bool _hover = false;
  bool _focus = false;
  double _dragWidth = 0;
  final FocusNode _focusNode = FocusNode();

  @override
  void dispose() {
    _focusNode.dispose();
    super.dispose();
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent) return KeyEventResult.ignored;
    if (event.logicalKey == LogicalKeyboardKey.arrowLeft) {
      widget.onChanged(widget.width - 8);
      return KeyEventResult.handled;
    }
    if (event.logicalKey == LogicalKeyboardKey.arrowRight) {
      widget.onChanged(widget.width + 8);
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final active = _hover || _focus;
    return Semantics(
      label: l10n.shellResizeSidebar,
      value: '${widget.width.round()} pixels',
      child: MouseRegion(
        cursor: SystemMouseCursors.resizeColumn,
        onEnter: (_) => setState(() => _hover = true),
        onExit: (_) => setState(() => _hover = false),
        child: Focus(
          focusNode: _focusNode,
          onFocusChange: (value) => setState(() => _focus = value),
          onKeyEvent: _onKey,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: _focusNode.requestFocus,
            onHorizontalDragStart: (_) {
              _dragWidth = widget.width;
              _focusNode.requestFocus();
            },
            onHorizontalDragUpdate: (details) {
              _dragWidth += details.delta.dx;
              widget.onChanged(_dragWidth);
            },
            onDoubleTap: widget.onReset,
            child: SizedBox(
              width: 8,
              child: Align(
                alignment: Alignment.centerRight,
                child: Container(
                  width: 2,
                  color: active ? tokens.accent : Colors.transparent,
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class SidebarContent extends ConsumerWidget {
  const SidebarContent({
    super.key,
    required this.me,
    required this.pendingCount,
    required this.location,
    required this.onSignOut,
    required this.onNavigate,
    this.rail = false,
    this.pinned = true,
    this.onTogglePin,
  });

  final BridgeMe me;
  final int pendingCount;
  final String location;
  final VoidCallback onSignOut;
  final ValueChanged<String> onNavigate;
  final bool rail;
  final bool pinned;
  final VoidCallback? onTogglePin;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final env = ref.watch(appConfigProvider).env.name;
    final isAdmin = me.user.role == UserRole.admin;
    return FocusTraversalGroup(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: EdgeInsets.symmetric(
              horizontal: rail ? AxonSpacing.space2 : AxonSpacing.space4,
              vertical: AxonSpacing.space3,
            ),
            child: Column(
              crossAxisAlignment: rail
                  ? CrossAxisAlignment.center
                  : CrossAxisAlignment.start,
              children: [
                if (rail)
                  const AxonMark(size: 36)
                else
                  Row(
                    children: [
                      const AxonLockup(height: 36),
                      const Spacer(),
                      if (onTogglePin != null)
                        AxonIconButton(
                          key: const ValueKey('sidebar-pin'),
                          icon: pinned ? LucideIcons.pinOff : LucideIcons.pin,
                          tooltip: pinned
                              ? l10n.shellUnpinSidebar
                              : l10n.shellPinSidebar,
                          onPressed: onTogglePin,
                        ),
                    ],
                  ),
                const SizedBox(height: AxonSpacing.space2),
                if (rail) AxonEnvMark(env: env) else AxonEnvChip(env: env),
              ],
            ),
          ),
          Expanded(
            child: SingleChildScrollView(
              // The vertical part keeps the first and last focus rings inside the clip.
              padding: const EdgeInsets.symmetric(
                horizontal: AxonSpacing.space2,
                vertical: AxonLayout.focusWidth,
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Semantics(
                    container: true,
                    label: l10n.shellPrimaryNavigation,
                    child: Column(
                      children: [
                        for (final item in primaryNav)
                          _SidebarLink(
                            item: item,
                            active: _isActive(location, item.to),
                            rail: rail,
                            onTap: () => onNavigate(item.to),
                          ),
                      ],
                    ),
                  ),
                  if (isAdmin) ...[
                    const SizedBox(height: AxonSpacing.space4),
                    Semantics(
                      container: true,
                      label: l10n.shellAdminNavigation,
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          if (!rail)
                            Padding(
                              padding: const EdgeInsets.symmetric(
                                horizontal: AxonSpacing.space3,
                                vertical: AxonSpacing.space1,
                              ),
                              child: ExcludeSemantics(
                                child: Text(
                                  l10n.shellAdminNavigation.toUpperCase(),
                                  style: AxonTypography.eyebrow.copyWith(
                                    color: tokens.inkMuted,
                                  ),
                                ),
                              ),
                            ),
                          for (final item in adminNav)
                            _SidebarLink(
                              item: item,
                              active: _isActive(location, item.to),
                              rail: rail,
                              badge:
                                  item.to == '/admin/users' && pendingCount > 0
                                  ? pendingCount
                                  : null,
                              onTap: () => onNavigate(item.to),
                            ),
                        ],
                      ),
                    ),
                  ],
                ],
              ),
            ),
          ),
          Container(
            decoration: BoxDecoration(
              border: Border(top: BorderSide(color: tokens.line)),
            ),
            padding: EdgeInsets.all(
              rail ? AxonSpacing.space1 : AxonSpacing.space2,
            ),
            child: _UserCard(
              me: me,
              rail: rail,
              onSignOut: onSignOut,
              onNavigate: onNavigate,
            ),
          ),
        ],
      ),
    );
  }

  bool _isActive(String current, String target) {
    if (target == '/') return current == '/';
    return current == target || current.startsWith('$target/');
  }
}

class _SidebarLink extends StatefulWidget {
  const _SidebarLink({
    required this.item,
    required this.active,
    required this.rail,
    required this.onTap,
    this.badge,
  });
  final NavItem item;
  final bool active;
  final bool rail;
  final VoidCallback onTap;
  final int? badge;

  @override
  State<_SidebarLink> createState() => _SidebarLinkState();
}

class _SidebarLinkState extends State<_SidebarLink> {
  final FocusNode _focusNode = FocusNode();

  @override
  void dispose() {
    _focusNode.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final item = widget.item;
    final active = widget.active;
    final rail = widget.rail;
    final badge = widget.badge;
    final label = item.label(l10n);
    final semantic = badge == null
        ? label
        : l10n.shellUsersPending(label, '$badge');
    final row = SizedBox(
      height: isTouchLayout(context) ? 44 : 36,
      child: Row(
        children: [
          Container(
            width: 2,
            color: active ? tokens.accent : Colors.transparent,
          ),
          const SizedBox(width: AxonSpacing.space2),
          Icon(
            item.icon,
            size: 16,
            color: active ? tokens.accent : tokens.inkMuted,
          ),
          if (!rail) ...[
            const SizedBox(width: AxonSpacing.space3),
            Expanded(
              child: Text(
                label,
                style:
                    (active ? AxonTypography.bodyStrong : AxonTypography.body)
                        .copyWith(color: active ? tokens.ink : tokens.inkMuted),
                overflow: TextOverflow.ellipsis,
              ),
            ),
            if (badge != null) ...[
              Text(
                '$badge',
                style: tabularNumbers(AxonTypography.labelMono)
                    .copyWith(color: tokens.ink),
              ),
              const SizedBox(width: AxonSpacing.space3),
            ],
          ],
        ],
      ),
    );
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 2),
      child: Tooltip(
        message: semantic,
        child: Semantics(
          container: true,
          button: true,
          selected: active,
          label: semantic,
          child: AxonFocusRing(
            child: Focus(
              key: ValueKey('nav-${item.to}'),
              focusNode: _focusNode,
              onKeyEvent: (node, event) {
                if (event is KeyDownEvent &&
                    (event.logicalKey == LogicalKeyboardKey.enter ||
                        event.logicalKey == LogicalKeyboardKey.space)) {
                  widget.onTap();
                  return KeyEventResult.handled;
                }
                return KeyEventResult.ignored;
              },
              child: Material(
                color: active ? tokens.accentSoft : Colors.transparent,
                borderRadius: BorderRadius.circular(AxonRadius.sm),
                child: InkWell(
                  canRequestFocus: false,
                  borderRadius: BorderRadius.circular(AxonRadius.sm),
                  onTap: widget.onTap,
                  child: ExcludeSemantics(child: row),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _UserCard extends StatelessWidget {
  const _UserCard({
    required this.me,
    required this.rail,
    required this.onSignOut,
    required this.onNavigate,
  });
  final BridgeMe me;
  final bool rail;
  final VoidCallback onSignOut;
  final ValueChanged<String> onNavigate;

  String _initials(String name) {
    final parts = name
        .trim()
        .split(RegExp(r'\s+'))
        .where((p) => p.isNotEmpty)
        .toList();
    if (parts.isEmpty) return '?';
    if (parts.length == 1) return parts.first.substring(0, 1).toUpperCase();
    return (parts.first.substring(0, 1) + parts.last.substring(0, 1))
        .toUpperCase();
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final tokens = context.axonTokens;
    final role = me.user.role == UserRole.admin
        ? l10n.shellRoleAdmin
        : l10n.shellRoleMember;
    final label = l10n.shellAccountMenu(me.user.displayName);
    final avatar = Container(
      width: 36,
      height: 36,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: tokens.accent,
        borderRadius: BorderRadius.circular(AxonRadius.sm),
      ),
      child: Text(
        _initials(me.user.displayName),
        style: AxonTypography.bodyStrong.copyWith(color: tokens.onAccent),
      ),
    );
    return Builder(
      builder: (cardContext) => Semantics(
        button: true,
        label: label,
        child: AxonFocusRing(
          child: InkWell(
            key: const ValueKey('user-card'),
            borderRadius: BorderRadius.circular(AxonRadius.sm),
            onTap: () async {
              final box = cardContext.findRenderObject() as RenderBox?;
              final overlay =
                  Overlay.of(cardContext).context.findRenderObject()
                      as RenderBox?;
              final offset = box == null || overlay == null
                  ? Offset.zero
                  : box.localToGlobal(Offset.zero, ancestor: overlay);
              final size = box?.size ?? Size.zero;
              final position = RelativeRect.fromLTRB(
                offset.dx,
                offset.dy - 96,
                overlay == null
                    ? 0
                    : overlay.size.width - offset.dx - size.width,
                overlay == null ? 0 : overlay.size.height - offset.dy + 96,
              );
              final selected = await showMenu<String>(
                context: cardContext,
                position: position,
                color: tokens.surface,
                items: [
                  _AccountMenuItem(
                    value: 'profile',
                    child: Text(
                      l10n.shellProfile,
                      style: AxonTypography.body.copyWith(color: tokens.ink),
                    ),
                  ),
                  const PopupMenuDivider(),
                  _AccountMenuItem(
                    value: 'sign_out',
                    child: Text(
                      l10n.authSignOut,
                      style: AxonTypography.body.copyWith(color: tokens.ink),
                    ),
                  ),
                ],
              );
              if (selected == 'profile') onNavigate('/profile');
              if (selected == 'sign_out') onSignOut();
            },
            child: ExcludeSemantics(
              child: Container(
                padding: EdgeInsets.all(
                  rail ? AxonSpacing.space1 : AxonSpacing.space2,
                ),
                decoration: BoxDecoration(
                  color: tokens.surface,
                  borderRadius: BorderRadius.circular(AxonRadius.sm),
                  border: Border.all(
                    color: tokens.line,
                    width: AxonLayout.hairline,
                  ),
                ),
                child: Row(
                  mainAxisAlignment: rail
                      ? MainAxisAlignment.center
                      : MainAxisAlignment.start,
                  children: [
                    avatar,
                    if (!rail) ...[
                      const SizedBox(width: AxonSpacing.space2),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Text(
                              me.user.displayName,
                              style: AxonTypography.bodyStrong.copyWith(
                                color: tokens.ink,
                              ),
                              overflow: TextOverflow.ellipsis,
                            ),
                            Text(
                              role,
                              style: AxonTypography.caption.copyWith(
                                color: tokens.inkMuted,
                              ),
                            ),
                          ],
                        ),
                      ),
                    ],
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _AccountMenuItem extends PopupMenuItem<String> {
  const _AccountMenuItem({required super.value, required super.child});

  @override
  PopupMenuItemState<String, _AccountMenuItem> createState() =>
      _AccountMenuItemState();
}

class _AccountMenuItemState
    extends PopupMenuItemState<String, _AccountMenuItem> {
  @override
  Widget build(BuildContext context) =>
      AxonFocusRing.inset(child: super.build(context));
}
