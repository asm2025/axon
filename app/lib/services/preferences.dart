import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:shared_preferences_linux/shared_preferences_linux.dart';
import 'package:shared_preferences_windows/shared_preferences_windows.dart';

import '../config/app_config.dart';

final appConfigProvider = Provider<AppConfig>(
  (ref) => AppConfig.fromEnvironment(),
);

/// The platform options that give each ENV its own preferences file on Windows and Linux.
SharedPreferencesOptions preferencesOptionsFor(
  AppConfig config,
  TargetPlatform platform,
) {
  final fileName = 'preferences.${config.env.name}';
  return switch (platform) {
    TargetPlatform.windows => SharedPreferencesWindowsOptions(
      fileName: fileName,
    ),
    TargetPlatform.linux => SharedPreferencesLinuxOptions(fileName: fileName),
    _ => const SharedPreferencesOptions(),
  };
}

final preferencesProvider = Provider<SharedPreferencesAsync>((ref) {
  final config = ref.watch(appConfigProvider);
  return SharedPreferencesAsync(
    options: preferencesOptionsFor(config, defaultTargetPlatform),
  );
});
