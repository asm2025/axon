import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'config/app_config.dart';
import 'l10n/generated/app_localizations.dart';
import 'providers/session_fetch.dart';
import 'router/app_router.dart';
import 'services/axon_bridge.dart';
import 'services/rust_axon_bridge.dart';
import 'services/window_title.dart';
import 'ui/theme/axon_theme.dart';
import 'ui/theme/theme_controller.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  final bridge = RustAxonBridge();
  await bridge.init();
  final config = AppConfig.fromEnvironment();
  await setWindowTitle(config.windowTitle);
  runApp(
    ProviderScope(
      retry: noProviderRetry,
      overrides: [bridgeProvider.overrideWithValue(bridge)],
      child: const AxonApp(),
    ),
  );
}

class AxonApp extends ConsumerWidget {
  const AxonApp({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final router = ref.watch(routerProvider);
    final themeMode = ref.watch(themeControllerProvider);
    return MaterialApp.router(
      title: 'axon',
      debugShowCheckedModeBanner: false,
      theme: buildAxonTheme(Brightness.light),
      darkTheme: buildAxonTheme(Brightness.dark),
      themeMode: themeMode,
      locale: const Locale('en', 'US'),
      localizationsDelegates: AppLocalizations.localizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      routerConfig: router,
    );
  }
}
