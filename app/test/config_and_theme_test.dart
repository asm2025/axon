import 'package:axon/config/app_config.dart';
import 'package:axon/services/preferences.dart';
import 'package:axon/ui/theme/axon_theme.dart';
import 'package:axon/ui/theme/theme_controller.dart';
import 'package:axon/ui/theme/tokens.g.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(useMemoryPreferences);

  test('app_config_derives_flavor_schemes_window_titles_and_env_pref_keys', () {
    const development = AppConfig(
      env: AppEnv.development,
      defaultApiBaseUrl: 'https://axongw.local:44410',
    );
    const qa = AppConfig(
      env: AppEnv.qa,
      defaultApiBaseUrl: 'https://api.qa.axon.example',
    );
    const production = AppConfig(
      env: AppEnv.production,
      defaultApiBaseUrl: 'https://api.axon.example',
    );
    expect(development.urlScheme, 'io.github.asm2025.axon.dev');
    expect(qa.urlScheme, 'io.github.asm2025.axon.qa');
    expect(production.urlScheme, 'io.github.asm2025.axon');
    expect(development.windowTitle, 'axon (dev)');
    expect(qa.windowTitle, 'axon (qa)');
    expect(production.windowTitle, 'axon');
    final keys = {
      development.prefKey('theme'),
      qa.prefKey('theme'),
      production.prefKey('theme'),
    };
    expect(keys.length, 3);
    expect(development.prefKey('theme'), 'axon.development.theme');
  });

  test('theme_controller_defaults_to_system_and_persists_per_env', () async {
    const development = AppConfig(
      env: AppEnv.development,
      defaultApiBaseUrl: 'https://axongw.local:44410',
    );
    const qa = AppConfig(
      env: AppEnv.qa,
      defaultApiBaseUrl: 'https://api.qa.axon.example',
    );
    final devContainer = ProviderContainer(
      overrides: [appConfigProvider.overrideWithValue(development)],
    );
    addTearDown(devContainer.dispose);
    expect(devContainer.read(themeControllerProvider), ThemeMode.system);
    await devContainer
        .read(themeControllerProvider.notifier)
        .setMode(ThemeMode.dark);
    await Future<void>.delayed(Duration.zero);
    expect(
      await SharedPreferencesAsync().getString(development.prefKey('theme')),
      'dark',
    );

    final qaContainer = ProviderContainer(
      overrides: [appConfigProvider.overrideWithValue(qa)],
    );
    addTearDown(qaContainer.dispose);
    expect(qaContainer.read(themeControllerProvider), ThemeMode.system);
    await Future<void>.delayed(Duration.zero);
    expect(qaContainer.read(themeControllerProvider), ThemeMode.system);

    final restoredContainer = ProviderContainer(
      overrides: [appConfigProvider.overrideWithValue(development)],
    );
    addTearDown(restoredContainer.dispose);
    restoredContainer.read(themeControllerProvider);
    await Future<void>.delayed(Duration.zero);
    await Future<void>.delayed(Duration.zero);
    expect(restoredContainer.read(themeControllerProvider), ThemeMode.dark);
  });

  test('axon_theme_maps_design_tokens_for_light_and_dark', () {
    for (final brightness in [Brightness.light, Brightness.dark]) {
      final theme = buildAxonTheme(brightness);
      final tokens = theme.extension<AxonThemeTokens>()!;
      expect(theme.scaffoldBackgroundColor, tokens.ground);
      expect(theme.colorScheme.primary, tokens.accent);
      expect(theme.colorScheme.surface, tokens.surface);
      expect(theme.dividerColor, tokens.line);
    }
  });

  test('app_config_rejects_unknown_or_missing_env', () {
    expect(() => AppEnv.parse('unknown'), throwsFormatException);
    if (const String.fromEnvironment('ENV').isEmpty) {
      expect(() => AppConfig.fromEnvironment(), throwsStateError);
    }
  });
}
