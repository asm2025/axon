import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../bridge/api/types.dart';
import 'session_fetch.dart';

final teamsProvider = FutureProvider.autoDispose<List<BridgeTeamMembership>>(
  (ref) => sessionFetch(ref, (bridge) => bridge.teams()),
);

final teamDetailProvider = FutureProvider.autoDispose
    .family<BridgeTeamDetail, String>(
      (ref, id) => sessionFetch(ref, (bridge) => bridge.team(id)),
    );

final teamInvitesProvider = FutureProvider.autoDispose
    .family<List<BridgeInvite>, String>(
      (ref, id) => sessionFetch(ref, (bridge) => bridge.invites(id)),
    );
