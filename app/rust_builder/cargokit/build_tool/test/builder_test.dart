import 'dart:io';

import 'package:build_tool/src/builder.dart';
import 'package:path/path.dart' as path;
import 'package:test/test.dart';

void main() {
  test('parseBuildConfiguration', () {
    var b = BuildEnvironment.parseBuildConfiguration('debug');
    expect(b, BuildConfiguration.debug);

    b = BuildEnvironment.parseBuildConfiguration('profile');
    expect(b, BuildConfiguration.profile);

    b = BuildEnvironment.parseBuildConfiguration('release');
    expect(b, BuildConfiguration.release);

    b = BuildEnvironment.parseBuildConfiguration('debug-dev');
    expect(b, BuildConfiguration.debug);

    b = BuildEnvironment.parseBuildConfiguration('profile');
    expect(b, BuildConfiguration.profile);

    b = BuildEnvironment.parseBuildConfiguration('profile-prod');
    expect(b, BuildConfiguration.profile);

    // fallback to release
    b = BuildEnvironment.parseBuildConfiguration('unknown');
    expect(b, BuildConfiguration.release);
  });

  test('reads the toolchain channel from rust-toolchain.toml', () {
    final dir = Directory.systemTemp.createTempSync('cargokit-test-');
    try {
      expect(readRustToolchainChannel(dir.path), isNull);
      File(path.join(dir.path, 'rust-toolchain.toml')).writeAsStringSync(
          '[toolchain]\nchannel = "1.100.1"\nprofile = "minimal"\n');
      expect(readRustToolchainChannel(dir.path), '1.100.1');
      File(path.join(dir.path, 'rust-toolchain.toml'))
          .writeAsStringSync('[toolchain]\nprofile = "minimal"\n');
      expect(readRustToolchainChannel(dir.path), isNull);
    } finally {
      dir.deleteSync(recursive: true);
    }
  });
}
