import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../bridge/api/types.dart';
import 'session_fetch.dart';

/// The signed-in user's gateway tokens, with the moment they were loaded so an expiry can be
/// compared against it.
final tokensProvider =
    FutureProvider.autoDispose<({List<BridgeToken> tokens, DateTime loadedAt})>(
      (ref) async {
        return sessionFetch(ref, (bridge) async {
          final tokens = await bridge.tokens();
          return (tokens: tokens, loadedAt: DateTime.now().toUtc());
        });
      },
    );
