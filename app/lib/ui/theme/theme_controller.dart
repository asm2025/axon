import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../services/preferences.dart';

final themeControllerProvider = NotifierProvider<ThemeController, ThemeMode>(
  ThemeController.new,
);

class ThemeController extends Notifier<ThemeMode> {
  @override
  ThemeMode build() {
    final prefs = ref.watch(preferencesProvider);
    final config = ref.watch(appConfigProvider);
    unawaited(_load(prefs, config.prefKey('theme')));
    return ThemeMode.system;
  }

  Future<void> _load(SharedPreferencesAsync prefs, String key) async {
    try {
      final value = await prefs.getString(key);
      if (value == null) return;
      for (final mode in ThemeMode.values) {
        if (mode.name == value) {
          state = mode;
          break;
        }
      }
    } catch (_) {
      // A missing or unreadable preference keeps the System default.
    }
  }

  Future<void> setMode(ThemeMode mode) async {
    state = mode;
    try {
      await ref
          .read(preferencesProvider)
          .setString(ref.read(appConfigProvider).prefKey('theme'), mode.name);
    } catch (_) {}
  }

  Future<void> toggle() async {
    final next = switch (state) {
      ThemeMode.system => ThemeMode.light,
      ThemeMode.light => ThemeMode.dark,
      ThemeMode.dark => ThemeMode.system,
    };
    await setMode(next);
  }
}
