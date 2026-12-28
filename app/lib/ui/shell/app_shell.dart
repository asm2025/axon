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
      body: LayoutBuilder(
        builder: (context, constraints) {
          final width = constraints.maxWidth;
          if (width < 600) {
            return MobileNav(
              me: me,
              pendingCount: pendingCount,
              location: widget.location,
              onSignOut: () => controller.signOut(),
              onNavigate: navigate,
              child: SingleChildScrollView(
                padding: const EdgeInsets.all(AxonSpacing.space4),
                child: content,
              ),
            );
          }
          if (width < 960) {
            return Row(
              children: [
                SidebarRail(
                  me: me,
                  pendingCount: pendingCount,
                  location: widget.location,
                  onSignOut: () => controller.signOut(),
                  onNavigate: navigate,
                ),
                Expanded(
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
          Expanded(
            child: Padding(
              padding: const EdgeInsets.fromLTRB(
                AxonSpacing.space6,
                AxonSpacing.space5,
                AxonSpacing.space6,
                AxonSpacing.space6,
              ),
              child: Align(
                alignment: Alignment.topLeft,
                child: ConstrainedBox(
                  constraints: const BoxConstraints(
                    maxWidth: AxonLayout.contentMax,
                  ),
                  child: SizedBox(width: double.infinity, child: content),
                ),
              ),
            ),
          ),
        ],
      ),
    );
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

  @override
  bool next(FocusNode currentNode) =>
      _shellScope(currentNode)?.nextFocus() ?? super.next(currentNode);

  @override
  bool previous(FocusNode currentNode) =>
      _shellScope(currentNode)?.previousFocus() ?? super.previous(currentNode);
}
