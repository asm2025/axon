import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../services/preferences.dart';

class SidebarLayout {
  const SidebarLayout({this.pinned = true, this.width = 248});
  final bool pinned;
  final double width;

  SidebarLayout copyWith({bool? pinned, double? width}) =>
      SidebarLayout(pinned: pinned ?? this.pinned, width: width ?? this.width);
}

const double sidebarMinWidth = 200;
const double sidebarMaxWidth = 480;
const double sidebarDefaultWidth = 248;

final sidebarLayoutProvider =
    NotifierProvider<SidebarController, SidebarLayout>(SidebarController.new);

class SidebarController extends Notifier<SidebarLayout> {
  static double clampWidth(double value) =>
      value.clamp(sidebarMinWidth, sidebarMaxWidth).toDouble();

  @override
  SidebarLayout build() {
    unawaited(_load());
    return const SidebarLayout();
  }

  Future<void> _load() async {
    try {
      final prefs = ref.read(preferencesProvider);
      final config = ref.read(appConfigProvider);
      final pinned = await prefs.getBool(config.prefKey('sidebar.pinned'));
      final width = await prefs.getDouble(config.prefKey('sidebar.width'));
      state = SidebarLayout(
        pinned: pinned ?? state.pinned,
        width: width == null ? state.width : clampWidth(width),
      );
    } catch (_) {}
  }

  Future<void> setPinned(bool pinned) async {
    state = state.copyWith(pinned: pinned);
    try {
      await ref
          .read(preferencesProvider)
          .setBool(
            ref.read(appConfigProvider).prefKey('sidebar.pinned'),
            pinned,
          );
    } catch (_) {}
  }

  Future<void> setWidth(double width) async {
    final clamped = clampWidth(width);
    state = state.copyWith(width: clamped);
    try {
      await ref
          .read(preferencesProvider)
          .setDouble(
            ref.read(appConfigProvider).prefKey('sidebar.width'),
            clamped,
          );
    } catch (_) {}
  }

  Future<void> resetWidth() => setWidth(sidebarDefaultWidth);
}
