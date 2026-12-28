import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

const MethodChannel windowTitleChannel = MethodChannel(
  'io.github.asm2025.axon/window',
);

/// Sets the native window title on desktop; mobile has no title bar.
Future<void> setWindowTitle(String title) async {
  final platform = defaultTargetPlatform;
  if (platform == TargetPlatform.windows ||
      platform == TargetPlatform.linux ||
      platform == TargetPlatform.macOS) {
    await windowTitleChannel.invokeMethod<void>('setTitle', title);
  }
}
