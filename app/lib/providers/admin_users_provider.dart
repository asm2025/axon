import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../bridge/api/types.dart';
import '../ui/shell/app_shell.dart';
import 'session_fetch.dart';

typedef AdminUsersQuery = ({String search, UserStatus? status, int page});

final adminUsersProvider = FutureProvider.autoDispose
    .family<BridgeUserPage, AdminUsersQuery>((ref, query) {
      return sessionFetch(
        ref,
        (bridge) => bridge.users(
          search: query.search.isEmpty ? null : query.search,
          status: query.status,
          page: query.page,
          pageSize: 20,
        ),
      );
    });

final adminUserDetailProvider = FutureProvider.autoDispose
    .family<BridgeUserDetail, String>(
      (ref, id) => sessionFetch(ref, (bridge) => bridge.user(id)),
    );

final adminOwnerlessTeamsProvider = FutureProvider.autoDispose
    .family<BridgeOwnerlessTeamPage, int>((ref, page) {
      return sessionFetch(
        ref,
        (bridge) => bridge.ownerlessTeams(page: page, pageSize: 20),
      );
    });

/// Invalidates the admin user lists, ownerless teams and pending count. Detail providers are
/// skipped when the user was deleted so the deleted resource is never fetched again.
void invalidateAdminUsers(WidgetRef ref, {bool includeDetails = true}) {
  ref.invalidate(pendingUsersCountProvider);
  ref.invalidate(adminUsersProvider);
  ref.invalidate(adminOwnerlessTeamsProvider);
  if (includeDetails) ref.invalidate(adminUserDetailProvider);
}
