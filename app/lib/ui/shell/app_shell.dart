import 'dart:async';

import 'package:flutter/services.dart';
import 'package:go_router/go_router.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';
import 'package:material_ui/material_ui.dart';

import '../../auth/auth_controller.dart';
import '../../auth/auth_state.dart';
import '../../bridge/api/types.dart';
import '../../l10n/generated/app_localizations.dart';
import '../../l10n/l10n.dart';
import '../../services/axon_bridge.dart';
import '../theme/axon_theme.dart';
import '../theme/tokens.g.dart';
import '../widgets/axon_icon_button.dart';
import '../widgets/theme_switcher.dart';
import 'mobile_nav.dart';
import 'rail.dart';
import 'sidebar.dart';
import 'sidebar_controller.dart';

final pendingUsersCountProvider = FutureProvider<int>((ref) async {
  final auth = ref.watch(authControllerProvider);
  if (auth is! AuthAuthenticated || auth.me.user.role != UserRole.admin) {
    return 0;
  }
  try {
    final page = await ref
        .watch(bridgeProvider)
        .users(status: UserStatus.pending, pageSize: 1);
    return page.total.toInt();
  } catch (error) {
    // The session the call was made for may be gone.
    if (!ref.mounted) return 0;
    ref.read(authControllerProvider.notifier).handleError(error);
    return 0;
  }
});

class AppShell extends ConsumerStatefulWidget {
  const AppShell({super.key, required this.location, required this.child});
  final String location;
  final Widget child;

  @override
  ConsumerState<AppShell> createState() => _AppShellState();
}

class _AppShellState extends ConsumerState<AppShell> {
  bool _overlayOpen = false;
  bool _openedByEdge = false;
  bool _edgeArmed = true;
  Timer? _hideTimer;
  final _overlayFocus = FocusNode();

  @override
  void didUpdateWidget(covariant AppShell oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.location != widget.location && _overlayOpen) {
      _closeOverlay();
    }
  }

  @override
  void dispose() {
    _hideTimer?.cancel();
    _overlayFocus.dispose();
    super.dispose();
  }

  void _cancelHide() => _hideTimer?.cancel();

  void _openOverlay({required bool fromEdge}) {
    _cancelHide();
    setState(() {
      _overlayOpen = true;
      _openedByEdge = fromEdge;
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && _overlayOpen) _overlayFocus.requestFocus();
    });
  }

  void _closeOverlay() {
    _cancelHide();
    setState(() {
      _overlayOpen = false;
      _edgeArmed = false;
    });
    _overlayFocus.unfocus();
  }

  void _scheduleEdgeHide() {
    if (!_openedByEdge) return;
    _cancelHide();
    _hideTimer = Timer(const Duration(milliseconds: 300), () {
      if (mounted && _overlayOpen) _closeOverlay();
    });
  }

  @override
  Widget build(BuildContext context) {
    final tokens = context.axonTokens;
    final auth = ref.watch(authControllerProvider);
    if (auth is! AuthAuthenticated) {
      return const SizedBox.shrink();
    }
    final me = auth.me;
    final pending = ref.watch(pendingUsersCountProvider);
    final pendingCount = pending.asData?.value ?? 0;
    final layout = ref.watch(sidebarLayoutProvider);
    final controller = ref.read(authControllerProvider.notifier);
    final sidebarController = ref.read(sidebarLayoutProvider.notifier);
    final l10n = context.l10n;
    final content = FocusTraversalGroup(
      policy: _ContentTraversalPolicy(),
      child: widget.child,
    );

    void navigate(String path) {
      if (_overlayOpen) _closeOverlay();
      context.go(path);
    }

    return Scaffold(
      backgroundColor: tokens.ground,
      body: FocusTraversalGroup(
        policy: _ShellTraversalPolicy(),
        child: LayoutBuilder(
          builder: (context, constraints) {
            final width = constraints.maxWidth;
            if (width < 600) {
              return MobileNav(
                me: me,
                pendingCount: pendingCount,
                location: widget.location,
                onSignOut: () => controller.signOut(),
                onNavigate: navigate,
                child: content,
              );
            }
            if (width < 960) {
              return Row(
                children: [
                  FocusTraversalOrder(
                    order: const NumericFocusOrder(1),
                    child: SidebarRail(
                      me: me,
                      pendingCount: pendingCount,
                      location: widget.location,
                      onSignOut: () => controller.signOut(),
                      onNavigate: navigate,
                    ),
                  ),
                  Expanded(
                    child: FocusTraversalOrder(
                      order: const NumericFocusOrder(2),
                      child: _workspace(
                        me,
                        pendingCount,
                        layout,
                        sidebarController,
                        navigate,
                        l10n,
                        showOpen: false,
                        content: content,
                      ),
                    ),
                  ),
                ],
              );
            }
            final pinned = layout.pinned;
            return MouseRegion(
              onHover: (_) => _edgeArmed = true,
              child: Stack(
                children: [
                  if (pinned)
                    Positioned(
                      left: 0,
                      top: 0,
                      bottom: 0,
                      width: layout.width,
                      child: Container(
                        decoration: BoxDecoration(
                          color: tokens.ground,
                          border: Border(right: BorderSide(color: tokens.line)),
                        ),
                        child: SidebarContent(
                          me: me,
                          pendingCount: pendingCount,
                          location: widget.location,
                          onSignOut: () => controller.signOut(),
                          onNavigate: navigate,
                          pinned: true,
                          onTogglePin: () => sidebarController.setPinned(false),
                        ),
                      ),
                    ),
                  Positioned.fill(
                    child: Padding(
                      padding: EdgeInsets.only(left: pinned ? layout.width : 0),
                      child: _workspace(
                        me,
                        pendingCount,
                        layout,
                        sidebarController,
                        navigate,
                        l10n,
                        showOpen: !pinned,
                        content: content,
                      ),
                    ),
                  ),
                  if (pinned)
                    Positioned(
                      left: layout.width - 4,
                      top: 0,
                      bottom: 0,
                      width: 8,
                      child: SidebarResizeHandle(
                        width: layout.width,
                        onChanged: sidebarController.setWidth,
                        onReset: sidebarController.resetWidth,
                      ),
                    ),
                  if (!pinned)
                    Positioned(
                      left: 0,
                      top: 0,
                      bottom: 0,
                      width: 8,
                      child: MouseRegion(
                        onEnter: (_) {
                          if (!_overlayOpen && _edgeArmed) {
                            _openOverlay(fromEdge: true);
                          }
                        },
                        child: const SizedBox(width: 8),
                      ),
                    ),
                  if (!pinned && _overlayOpen) ...[
                    Positioned(
                      left: 0,
                      top: 0,
                      bottom: 0,
                      width: layout.width,
                      child: Focus(
                        focusNode: _overlayFocus,
                        onKeyEvent: (node, event) {
                          if (event is KeyDownEvent &&
                              event.logicalKey == LogicalKeyboardKey.escape) {
                            _closeOverlay();
                            return KeyEventResult.handled;
                          }
                          return KeyEventResult.ignored;
                        },
                        child: MouseRegion(
                          onEnter: (_) => _cancelHide(),
                          onExit: (_) => _scheduleEdgeHide(),
                          child: Container(
                            decoration: BoxDecoration(
                              color: tokens.ground,
                              boxShadow: [tokens.shadowFloat],
                              border: Border(
                                right: BorderSide(color: tokens.line),
                              ),
                            ),
                            child: Stack(
                              children: [
                                SidebarContent(
                                  me: me,
                                  pendingCount: pendingCount,
                                  location: widget.location,
                                  onSignOut: () => controller.signOut(),
                                  onNavigate: navigate,
                                  pinned: false,
                                  onTogglePin: () {
                                    _closeOverlay();
                                    sidebarController.setPinned(true);
                                  },
                                ),
                                Positioned(
                                  right: 0,
                                  top: 0,
                                  bottom: 0,
                                  width: 8,
                                  child: SidebarResizeHandle(
                                    width: layout.width,
                                    onChanged: sidebarController.setWidth,
                                    onReset: sidebarController.resetWidth,
                                  ),
                                ),
                              ],
                            ),
                          ),
                        ),
                      ),
                    ),
                  ],
                ],
              ),
            );
          },
        ),
      ),
    );
  }

  Widget _workspace(
    BridgeMe me,
    int pendingCount,
    SidebarLayout layout,
    SidebarController sidebarController,
    ValueChanged<String> navigate,
    AppLocalizations l10n, {
    required bool showOpen,
    required Widget content,
  }) {
    return FocusTraversalGroup(
      policy: _WorkspaceTraversalPolicy(),
      child: Column(
        children: [
          Padding(
            padding: EdgeInsets.fromLTRB(
              showOpen ? AxonSpacing.space4 : AxonSpacing.space6,
              AxonSpacing.space4,
              AxonSpacing.space6,
              0,
            ),
            child: Row(
              children: [
                if (showOpen)
                  AxonIconButton(
                    key: const ValueKey('open-sidebar'),
                    size: 40,
                    icon: LucideIcons.panelLeft,
                    tooltip: l10n.shellOpenSidebar,
                    onPressed: () => _openOverlay(fromEdge: false),
                  ),
                const Spacer(),
                const ThemeSwitcher(),
              ],
            ),
          ),
          Expanded(child: _WorkspaceContent(child: content)),
        ],
      ),
    );
  }
}

class _WorkspaceContent extends StatelessWidget {
  const _WorkspaceContent({required this.child});
  final Widget child;

  @override
  Widget build(BuildContext context) => child;
}

List<FocusNode> _rankFocusNodes(
  Iterable<FocusNode> sorted,
  int Function(FocusNode node) rank,
) {
  final buckets = <int, List<FocusNode>>{};
  for (final node in sorted) {
    buckets.putIfAbsent(rank(node), () => <FocusNode>[]).add(node);
  }
  final keys = buckets.keys.toList()..sort();
  return [for (final key in keys) ...buckets[key]!];
}

/// Orders the shell regions: sidebar, its resize handle, then the workspace.
class _ShellTraversalPolicy extends ReadingOrderTraversalPolicy {
  @override
  Iterable<FocusNode> sortDescendants(
    Iterable<FocusNode> descendants,
    FocusNode currentNode,
  ) {
    final sorted = super.sortDescendants(descendants, currentNode);
    final ranked = _rankFocusNodes(sorted, (node) {
      final ctx = node.context;
      if (ctx == null) return 2;
      if (ctx.findAncestorWidgetOfExactType<SidebarContent>() != null) {
        return 0;
      }
      if (ctx.findAncestorWidgetOfExactType<SidebarResizeHandle>() != null) {
        return 1;
      }
      return 2;
    });
    return ranked;
  }
}

/// Orders the workspace header controls before the page content.
class _WorkspaceTraversalPolicy extends ReadingOrderTraversalPolicy {
  @override
  Iterable<FocusNode> sortDescendants(
    Iterable<FocusNode> descendants,
    FocusNode currentNode,
  ) {
    final sorted = super.sortDescendants(descendants, currentNode);
    return _rankFocusNodes(sorted, (node) {
      final ctx = node.context;
      if (ctx != null &&
          ctx.findAncestorWidgetOfExactType<_WorkspaceContent>() != null) {
        return 1;
      }
      return 0;
    });
  }
}

/// Moves Tab on to the shell when the screen has nothing to focus.
///
/// A screen's route takes the focus when it opens. Flutter leaves a route only from its first or
/// last focusable control, so on a screen without one Tab would never reach the navigation.
class _ContentTraversalPolicy extends ReadingOrderTraversalPolicy {
  FocusScopeNode? _shellScope(FocusNode node) {
    final scope = node.nearestScope;
    return scope == null || scope.traversalDescendants.isNotEmpty
        ? null
        : scope.enclosingScope;
  }

  /// Whether the page's own scope has focus, before any of its controls.
  bool _isPageScope(FocusNode node) {
    final scope = node.nearestScope;
    return scope == node && scope?.enclosingScope != null;
  }

  @override
  bool next(FocusNode currentNode) {
    if (_isPageScope(currentNode)) {
      return currentNode.nearestScope!.enclosingScope!.nextFocus();
    }
    return _shellScope(currentNode)?.nextFocus() ?? super.next(currentNode);
  }

  @override
  bool previous(FocusNode currentNode) {
    if (_isPageScope(currentNode)) {
      return currentNode.nearestScope!.enclosingScope!.previousFocus();
    }
    return _shellScope(currentNode)?.previousFocus() ??
        super.previous(currentNode);
  }
}
