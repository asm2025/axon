/// The three deployment environments of the app.
enum AppEnv {
  development,
  qa,
  production;

  static AppEnv parse(String value) {
    for (final env in AppEnv.values) {
      if (env.name == value) return env;
    }
    throw FormatException(
      'Unknown ENV "$value": expected development, qa or production',
    );
  }
}

/// Runtime configuration from the `ENV` and `API_BASE_URL` dart-defines.
class AppConfig {
  const AppConfig({required this.env, required this.defaultApiBaseUrl});

  factory AppConfig.fromEnvironment() {
    const rawEnv = String.fromEnvironment('ENV');
    if (rawEnv.isEmpty) {
      throw StateError(
        'ENV dart-define is required: pass --dart-define-from-file=config/<env>.json',
      );
    }
    final env = AppEnv.parse(rawEnv);
    const configured = String.fromEnvironment('API_BASE_URL');
    return AppConfig(
      env: env,
      defaultApiBaseUrl: configured.isEmpty ? defaultUrlFor(env) : configured,
    );
  }

  final AppEnv env;
  final String defaultApiBaseUrl;

  static String defaultUrlFor(AppEnv env) => switch (env) {
    AppEnv.development => 'https://axongw.local:44410',
    AppEnv.qa => 'https://api.qa.axon.example',
    AppEnv.production => 'https://api.axon.example',
  };

  String get urlScheme => switch (env) {
    AppEnv.development => 'io.github.asm2025.axon.dev',
    AppEnv.qa => 'io.github.asm2025.axon.qa',
    AppEnv.production => 'io.github.asm2025.axon',
  };

  String get windowTitle => switch (env) {
    AppEnv.development => 'axon (dev)',
    AppEnv.qa => 'axon (qa)',
    AppEnv.production => 'axon',
  };

  String prefKey(String name) => 'axon.${env.name}.$name';

  String get callbackUri => '$urlScheme:/auth/callback';

  String get logoutUri => '$urlScheme:/auth/logout';
}
