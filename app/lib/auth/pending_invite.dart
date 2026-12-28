import 'package:flutter_riverpod/flutter_riverpod.dart';

/// An invite code held in memory while the user signs in, so it survives the round trip through
/// once-only sign-in flows without ever touching disk or caches.
///
/// It is a plain object rather than a notifier because the router's `redirect` writes it during
/// the first build, when modifying a provider's state is not allowed. Nothing watches it.
class PendingInvite {
  String? _code;

  bool get isHeld => _code != null;

  void set(String code) {
    final trimmed = code.trim();
    if (trimmed.isEmpty) return;
    _code = trimmed;
  }

  String? take() {
    final code = _code;
    _code = null;
    return code;
  }

  void clear() {
    _code = null;
  }

  @override
  String toString() => isHeld ? 'PendingInvite(held)' : 'PendingInvite(empty)';
}

final pendingInviteProvider = Provider<PendingInvite>((ref) => PendingInvite());
