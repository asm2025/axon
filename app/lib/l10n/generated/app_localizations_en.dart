// ignore_for_file: deprecated_member_use

// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for English (`en`).
class AppLocalizationsEn extends AppLocalizations {
  AppLocalizationsEn([String locale = 'en']) : super(locale);

  @override
  String get errorsBadRequest =>
      'The request could not be read. Check what was sent and try again.';

  @override
  String get errorsHeaderNotAllowed =>
      'That header cannot be used with this credential.';

  @override
  String get errorsUnauthenticated =>
      'Your session is not valid. Sign in again.';

  @override
  String get errorsAccountPending => 'Your account is waiting for approval.';

  @override
  String get errorsAccountDisabled =>
      'Your account has been disabled. Ask an administrator to re-enable it.';

  @override
  String get errorsForbidden => 'You do not have permission to do that.';

  @override
  String get errorsGatewayTokenNotAllowed =>
      'A gateway token cannot be used for this action. Sign in as a user instead.';

  @override
  String get errorsNotFound =>
      'The item was not found. It may have been removed.';

  @override
  String get errorsMethodNotAllowed => 'That action is not supported here.';

  @override
  String get errorsConflict =>
      'That change conflicts with the current state. Reload and try again.';

  @override
  String get errorsLastAdmin => 'axon needs at least one active administrator.';

  @override
  String get errorsLastTeamOwner => 'A team needs at least one owner.';

  @override
  String get errorsSoleTeamOwner =>
      'This user is the only active owner of one or more teams.';

  @override
  String get errorsTokenLimitReached =>
      'You have reached the limit of gateway tokens.';

  @override
  String get errorsPayloadTooLarge => 'The request is too large.';

  @override
  String get errorsUnsupportedMediaType =>
      'That content type is not supported.';

  @override
  String get errorsValidationFailed =>
      'Some fields need attention. Check them and try again.';

  @override
  String get errorsInviteInvalid =>
      'This invite is not valid or has been revoked.';

  @override
  String get errorsRateLimited =>
      'Too many requests. Wait a moment and try again.';

  @override
  String get errorsInternal => 'Something went wrong on the server. Try again.';

  @override
  String get errorsServiceUnavailable =>
      'The service is temporarily unavailable. Try again in a moment.';

  @override
  String get errorsRequestTimeout => 'The request took too long. Try again.';

  @override
  String get errorsProviderAuthFailed =>
      'The provider refused this key. Check the key and try again.';

  @override
  String get errorsProviderFailed => 'The provider request failed. Try again.';

  @override
  String get errorsProviderTimeout => 'The provider took too long. Try again.';

  @override
  String get errorsUnsupportedParameter =>
      'That request parameter is not supported here.';

  @override
  String get errorsContextLengthExceeded =>
      'The prompt is longer than the model can accept.';

  @override
  String get errorsProviderRejected => 'The provider rejected the request.';

  @override
  String get errorsModelNotFound => 'That model was not found.';

  @override
  String get errorsCapabilityUnsupported =>
      'The model or provider does not support something this request needs.';

  @override
  String get errorsQuotaExceeded =>
      'Your quota is used up. Wait for it to reset or ask an administrator.';

  @override
  String get errorsNoCapableProvider =>
      'No provider can serve this request right now. Try again later.';

  @override
  String get errorsNetworkError =>
      'axon could not be reached. Check your connection and try again.';

  @override
  String get errorsStorageError =>
      'axon could not use this device\'s secure storage. Try again.';

  @override
  String get errorsWrongApiKey =>
      'That key is not valid. Check the key and try again.';

  @override
  String get errorsUnknown => 'Something went wrong. Try again.';

  @override
  String get authSignInTitle => 'Sign in to axon';

  @override
  String get authSignInOidcBody => 'Use your organization account to continue.';

  @override
  String get authSignInButton => 'Sign in';

  @override
  String get authSigningIn => 'Signing in…';

  @override
  String get authSignInFailed => 'Sign-in could not be started. Try again.';

  @override
  String get authApiKeyLabel => 'Local key';

  @override
  String get authApiKeyPlaceholder => 'Paste your local key';

  @override
  String get authApiKeyHelp =>
      'The key is kept in this device\'s secure storage and is removed when you sign out.';

  @override
  String get authShowSecret => 'Show value';

  @override
  String get authHideSecret => 'Hide value';

  @override
  String get authSigningOut => 'Signing out…';

  @override
  String get authSignOutErrorTitle => 'axon could not sign out';

  @override
  String get authSignOutErrorBody =>
      'The session could not be removed from this device. Try again.';

  @override
  String get authCallbackTitle => 'Completing sign-in';

  @override
  String get authCallbackBody => 'axon is confirming your session.';

  @override
  String get authCallbackFailed => 'Sign-in could not be completed. Try again.';

  @override
  String get authProfileErrorTitle => 'Your account could not be loaded';

  @override
  String get authSignOut => 'Sign out';

  @override
  String get authCheckingSession => 'Checking your session…';

  @override
  String get shellPrimaryNavigation => 'Primary navigation';

  @override
  String get shellAdminNavigation => 'Admin';

  @override
  String get shellSidebar => 'Sidebar';

  @override
  String get shellOpenSidebar => 'Open sidebar';

  @override
  String get shellPinSidebar => 'Pin sidebar';

  @override
  String get shellUnpinSidebar => 'Unpin sidebar';

  @override
  String get shellResizeSidebar => 'Resize sidebar';

  @override
  String get shellHome => 'Home';

  @override
  String get shellTokens => 'Tokens';

  @override
  String get shellTeams => 'Teams';

  @override
  String get shellUsers => 'Users';

  @override
  String get shellAudit => 'Audit';

  @override
  String get shellProfile => 'Profile';

  @override
  String get shellMore => 'More';

  @override
  String get shellCloseMenu => 'Close menu';

  @override
  String shellAccountMenu(String name) {
    return '$name, account menu';
  }

  @override
  String shellUsersPending(String label, String total) {
    return '$label, $total pending';
  }

  @override
  String get shellMobileNavigation => 'Mobile navigation';

  @override
  String get shellRoleMember => 'member';

  @override
  String get shellRoleAdmin => 'admin';

  @override
  String get shellRoleOwner => 'owner';

  @override
  String get homeTitle => 'Home';

  @override
  String get homeBody =>
      'Your account at a glance. Create a gateway token or a team to get started.';

  @override
  String get homeNextSteps => 'Next steps';

  @override
  String get homeCreateToken => 'Create a gateway token';

  @override
  String get homeCreateTeam => 'Create a team';

  @override
  String get homeName => 'Name';

  @override
  String get homeEmail => 'Email';

  @override
  String get homeRole => 'Role';

  @override
  String get homeStatus => 'Status';

  @override
  String get homeAuthMode => 'Auth mode';

  @override
  String get homeTeams => 'Teams';

  @override
  String get homeLocalKey => 'Local key';

  @override
  String get tokensTitle => 'Tokens';

  @override
  String get tokensDescription =>
      'Gateway tokens are accepted only on the /v1/* front doors.';

  @override
  String get tokensCreate => 'Create token';

  @override
  String get tokensColumnsName => 'Name';

  @override
  String get tokensColumnsOwner => 'Owner';

  @override
  String get tokensColumnsToken => 'Token';

  @override
  String get tokensColumnsExpires => 'Expires';

  @override
  String get tokensColumnsLastUsed => 'Last used';

  @override
  String get tokensColumnsActions => 'Actions';

  @override
  String get tokensExpired => 'Expired';

  @override
  String get tokensRevoke => 'Revoke';

  @override
  String get tokensLoading => 'Loading tokens…';

  @override
  String get tokensEmpty => 'No gateway tokens yet.';

  @override
  String get tokensCreateTitle => 'Create token';

  @override
  String get tokensCreateDescription =>
      'Choose an owner, give the token a name, and choose when it expires.';

  @override
  String get tokensNameLabel => 'Name';

  @override
  String get tokensOwnerLabel => 'Owner';

  @override
  String get tokensOwnerPersonal => 'Personal';

  @override
  String get tokensNamePlaceholder => 'ci-runner';

  @override
  String get tokensNameHelp => '1 to 100 characters.';

  @override
  String get tokensNameError => 'Enter a name of 1 to 100 characters.';

  @override
  String get tokensExpiryLabel => 'Expiry';

  @override
  String get tokensExpiryNever => 'Never';

  @override
  String get tokensExpiry30d => '30 days';

  @override
  String get tokensExpiry90d => '90 days';

  @override
  String get tokensExpiry365d => '365 days';

  @override
  String get tokensExpiryCustom => 'Custom';

  @override
  String get tokensCustomExpiryLabel => 'Custom expiry';

  @override
  String get tokensCustomExpiryPick => 'Choose date and time';

  @override
  String get tokensCustomExpiryError => 'Choose a time in the future.';

  @override
  String get tokensCreating => 'Creating…';

  @override
  String get tokensRevealTitle => 'Token created';

  @override
  String get tokensRevealOnce => 'Shown once';

  @override
  String get tokensRevealWarning =>
      'Copy this token now. It will not be shown again.';

  @override
  String get tokensDone => 'Done';

  @override
  String get tokensRevokeTitle => 'Revoke token';

  @override
  String tokensRevokeDescription(String name, String prefix) {
    return 'Revoke “$name” ($prefix)? Requests using it stop working at once.';
  }

  @override
  String get tokensRevoking => 'Revoking…';

  @override
  String tokensRevoked(String name) {
    return 'Revoked “$name”.';
  }

  @override
  String get teamsTitle => 'Teams';

  @override
  String get teamsDescription => 'Teams you belong to.';

  @override
  String get teamsCreate => 'Create team';

  @override
  String get teamsCreateTitle => 'Create team';

  @override
  String get teamsCreateDescription =>
      'Give the new team a name. You will be its owner.';

  @override
  String get teamsTeamName => 'Team name';

  @override
  String get teamsNameError => 'Enter a name of 1 to 100 characters.';

  @override
  String get teamsCreating => 'Creating…';

  @override
  String get teamsColumnsTeam => 'Team';

  @override
  String get teamsColumnsRole => 'Role';

  @override
  String get teamsColumnsCreated => 'Created';

  @override
  String get teamsColumnsName => 'Name';

  @override
  String get teamsColumnsEmail => 'Email';

  @override
  String get teamsColumnsStatus => 'Status';

  @override
  String get teamsColumnsJoined => 'Joined';

  @override
  String get teamsColumnsExpires => 'Expires';

  @override
  String get teamsColumnsActions => 'Actions';

  @override
  String get teamsLoading => 'Loading teams…';

  @override
  String get teamsLoadingDetail => 'Loading team…';

  @override
  String get teamsEmpty => 'No teams yet.';

  @override
  String get teamsBack => 'Back to teams';

  @override
  String get teamsRename => 'Rename';

  @override
  String get teamsRenameTitle => 'Rename team';

  @override
  String get teamsRenameDescription =>
      'Everyone in the team sees the new name.';

  @override
  String get teamsJoinWithInvite => 'Join with invite';

  @override
  String get teamsInviteMember => 'Invite member';

  @override
  String get teamsInviteTitle => 'Invite member';

  @override
  String get teamsInviteDescription =>
      'Create an invite link for a new member.';

  @override
  String get teamsEmailLabel => 'Email';

  @override
  String get teamsEmailHelp => 'Leave blank for anyone with the link.';

  @override
  String get teamsCreateInvite => 'Create invite';

  @override
  String get teamsInviteCreatedTitle => 'Invite created';

  @override
  String get teamsInviteWarning =>
      'Copy this invite link now. It will not be shown again.';

  @override
  String get teamsShownOnce => 'Shown once';

  @override
  String get teamsDone => 'Done';

  @override
  String get teamsMembersTitle => 'Members';

  @override
  String get teamsMakeOwner => 'Make owner';

  @override
  String get teamsMakeOwnerNeedsActive =>
      'Only an active user can become an owner.';

  @override
  String get teamsMakeMember => 'Make member';

  @override
  String get teamsMakeMemberTitle => 'Make member';

  @override
  String teamsDemoteDescription(String name, String team) {
    return 'Make $name a member of $team?';
  }

  @override
  String get teamsRemove => 'Remove';

  @override
  String get teamsRemoveTitle => 'Remove member';

  @override
  String teamsRemoveDescription(String name, String team) {
    return 'Remove $name from $team?';
  }

  @override
  String get teamsRemoving => 'Removing…';

  @override
  String get teamsOpenInvitesTitle => 'Open invites';

  @override
  String get teamsInvitesLoading => 'Loading invites…';

  @override
  String get teamsInvitesEmpty => 'No open invites.';

  @override
  String get teamsAnyoneWithLink => 'Anyone with the link';

  @override
  String get teamsRevoke => 'Revoke';

  @override
  String get teamsRevokeInviteTitle => 'Revoke invite';

  @override
  String teamsRevokeInviteDescription(String who) {
    return 'Revoke the invite for $who? The link stops working at once.';
  }

  @override
  String get teamsRevoking => 'Revoking…';

  @override
  String get teamsLeave => 'Leave team';

  @override
  String get teamsLeaveTitle => 'Leave team';

  @override
  String teamsLeaveDescription(String team) {
    return 'Leave $team? You lose access to it at once.';
  }

  @override
  String get teamsLeaving => 'Leaving…';

  @override
  String get teamsDangerTitle => 'Danger zone';

  @override
  String get teamsDeleteBody =>
      'Deleting the team removes its members, invites and resources. This cannot be undone.';

  @override
  String get teamsDeleteTeam => 'Delete team';

  @override
  String get teamsDeleteTitle => 'Delete team';

  @override
  String teamsDeleteDescription(String name) {
    return 'Delete $name and everything it owns? Type the team name to confirm.';
  }

  @override
  String get teamsDeleting => 'Deleting…';

  @override
  String get inviteTitle => 'Join a team';

  @override
  String get inviteDescription =>
      'Open an invite link or paste the code you received.';

  @override
  String get inviteDialogDescription =>
      'Paste the invite link or code to see the team you are joining.';

  @override
  String get inviteCodeLabel => 'Invite link or code';

  @override
  String get inviteCodePlaceholder => 'https://…/invite#… or a code';

  @override
  String get inviteCodeHelp => 'Paste the full invite link or just the code.';

  @override
  String get inviteCodeError => 'Enter an invite link or code.';

  @override
  String get inviteCheck => 'Check invite';

  @override
  String get inviteChecking => 'Checking…';

  @override
  String get inviteCheckingInvite => 'Checking invite…';

  @override
  String get inviteConfirmTitle => 'Confirm invite';

  @override
  String get inviteTeamLabel => 'Team';

  @override
  String inviteExpires(String date) {
    return 'The invite expires $date.';
  }

  @override
  String get inviteJoin => 'Join team';

  @override
  String get inviteJoining => 'Joining…';

  @override
  String get inviteOpenInApp => 'Open in the app';

  @override
  String get inviteCancel => 'Cancel';

  @override
  String get adminUsersTitle => 'Users';

  @override
  String get adminUsersDescription =>
      'Search, filter and manage the users of this deployment.';

  @override
  String get adminUsersSearchLabel => 'Search users';

  @override
  String get adminUsersSearchPlaceholder => 'Search name or email';

  @override
  String get adminUsersStatusFilter => 'Status filter';

  @override
  String get adminUsersFilterAll => 'All';

  @override
  String get adminUsersFilterPending => 'Pending';

  @override
  String get adminUsersFilterActive => 'Active';

  @override
  String get adminUsersFilterDisabled => 'Disabled';

  @override
  String get adminUsersLoading => 'Loading users…';

  @override
  String get adminUsersEmpty => 'No users match these filters.';

  @override
  String get adminUsersColumnsUser => 'User';

  @override
  String get adminUsersColumnsRole => 'Role';

  @override
  String get adminUsersColumnsStatus => 'Status';

  @override
  String get adminUsersColumnsLastSeen => 'Last seen';

  @override
  String get adminUsersColumnsActions => 'Actions';

  @override
  String get adminUsersApprove => 'Approve';

  @override
  String get adminUsersApproving => 'Approving…';

  @override
  String get adminUsersDetails => 'Details';

  @override
  String get adminUsersOwnerlessTitle => 'Teams without an active owner';

  @override
  String get adminUsersNoOwner => 'No owner';

  @override
  String get adminUsersMakeOwner => 'Make owner';

  @override
  String get adminUsersRemoveOwner => 'Remove as owner';

  @override
  String get adminUsersRemoveOwnerTitle => 'Remove as owner';

  @override
  String adminUsersRemoveOwnerDescription(String name, String team) {
    return 'Remove $name as an owner of $team?';
  }

  @override
  String get adminUsersDeleteTeam => 'Delete team';

  @override
  String get adminUsersDeleteTeamTitle => 'Delete team';

  @override
  String adminUsersDeleteTeamDescription(String name) {
    return 'Delete $name and everything it owns? Type the team name to confirm.';
  }

  @override
  String get adminUsersTeamName => 'Team name';

  @override
  String get adminUsersDeleting => 'Deleting…';

  @override
  String get adminUsersLocalUserOwns =>
      'The local user of api_key mode owns this team, so only an owner made here can delete it.';

  @override
  String get adminUsersDetailTitle => 'User details';

  @override
  String get adminUsersDetailDescription =>
      'The account, its role and its teams.';

  @override
  String get adminUsersLoadingUser => 'Loading user…';

  @override
  String get adminUsersUserId => 'User ID';

  @override
  String get adminUsersEmail => 'Email';

  @override
  String get adminUsersEmailVerified => 'Verified';

  @override
  String get adminUsersEmailUnverified => 'Not verified';

  @override
  String get adminUsersRole => 'Role';

  @override
  String get adminUsersStatus => 'Status';

  @override
  String get adminUsersCreated => 'Created';

  @override
  String get adminUsersLastSeen => 'Last seen';

  @override
  String get adminUsersViewAudit => 'View audit log';

  @override
  String get adminUsersTeamsTitle => 'Teams';

  @override
  String get adminUsersTeamsEmpty => 'No teams yet.';

  @override
  String get adminUsersInvitedBy => 'Invited by';

  @override
  String get adminUsersUnknownInviter => 'Unknown or removed user';

  @override
  String get adminUsersInviterUnavailable => 'Name could not be loaded';

  @override
  String get adminUsersReenable => 'Re-enable';

  @override
  String get adminUsersDisable => 'Disable user';

  @override
  String get adminUsersDisableTitle => 'Disable user';

  @override
  String adminUsersDisableDescription(String name) {
    return 'Disable $name? They cannot sign in until re-enabled.';
  }

  @override
  String get adminUsersDisabling => 'Disabling…';

  @override
  String get adminUsersMakeAdmin => 'Make admin';

  @override
  String get adminUsersMakeAdminTitle => 'Make admin';

  @override
  String adminUsersMakeAdminDescription(String name) {
    return 'Make $name an administrator?';
  }

  @override
  String get adminUsersMakeMember => 'Make member';

  @override
  String get adminUsersMakeMemberTitle => 'Make member';

  @override
  String adminUsersMakeMemberDescription(String name) {
    return 'Make $name a member?';
  }

  @override
  String get adminUsersDeleteUser => 'Delete user';

  @override
  String get adminUsersDeleteUserTitle => 'Delete user';

  @override
  String adminUsersDeleteUserDescription(String name) {
    return 'Delete $name? This cannot be undone.';
  }

  @override
  String get adminUsersSoleTeamOwnerGuidance =>
      'Disable the user, settle these teams in Teams without an active owner on this page, then delete the user.';

  @override
  String get adminAuditTitle => 'Audit';

  @override
  String get adminAuditDescription =>
      'Recent activity across this deployment, newest first.';

  @override
  String get adminAuditKindLabel => 'Kind';

  @override
  String get adminAuditKindAll => 'All kinds';

  @override
  String get adminAuditRangeLabel => 'Time range';

  @override
  String get adminAuditRangeAll => 'All';

  @override
  String get adminAuditRange1h => '1h';

  @override
  String get adminAuditRange24h => '24h';

  @override
  String get adminAuditRange7d => '7d';

  @override
  String get adminAuditRange30d => '30d';

  @override
  String get adminAuditRangeCustom => 'Custom';

  @override
  String get adminAuditFromLabel => 'From';

  @override
  String get adminAuditToLabel => 'To';

  @override
  String get adminAuditRangeError =>
      'The start time must be before the end time.';

  @override
  String get adminAuditUserLabel => 'User ID';

  @override
  String get adminAuditUserPlaceholder => 'UUID';

  @override
  String get adminAuditUserError => 'Enter a valid UUID.';

  @override
  String get adminAuditApplyFilters => 'Apply filters';

  @override
  String get adminAuditClearFilters => 'Clear filters';

  @override
  String get adminAuditRefresh => 'Refresh';

  @override
  String get adminAuditLoading => 'Loading audit events…';

  @override
  String get adminAuditEmpty => 'No audit events match these filters.';

  @override
  String get adminAuditTimelineLabel => 'Audit events';

  @override
  String get adminAuditIdActor => 'Actor';

  @override
  String get adminAuditIdUser => 'User';

  @override
  String get adminAuditIdTeam => 'Team';

  @override
  String get adminAuditIdItem => 'Item';

  @override
  String adminAuditDetailsChange(String from, String to) {
    return '$from → $to';
  }

  @override
  String adminAuditDetailsStatus(String status) {
    return 'status: $status';
  }

  @override
  String get profileTitle => 'Profile';

  @override
  String get profileIdentityTitle => 'Identity';

  @override
  String get profileName => 'Name';

  @override
  String get profileEmail => 'Email';

  @override
  String get profileEmailVerified => 'Verified';

  @override
  String get profileEmailUnverified => 'Not verified';

  @override
  String get profileManageAccount => 'Manage account at identity provider';

  @override
  String get profileApiKeyBody =>
      'This deployment uses one local key. There is no separate account to manage here.';

  @override
  String get profileAccountTitle => 'Account';

  @override
  String get profileRole => 'Role';

  @override
  String get profileStatus => 'Status';

  @override
  String get profileMemberSince => 'Member since';

  @override
  String get profileTeams => 'Teams';

  @override
  String get profileTeamsEmpty => 'You have not joined a team yet.';

  @override
  String get profileDangerTitle => 'Danger zone';

  @override
  String get profileDeleteBody =>
      'Deleting your account removes you from axon. This cannot be undone.';

  @override
  String get profileDeleteAccount => 'Delete my axon account';

  @override
  String get profileDeleteTitle => 'Delete my axon account';

  @override
  String get profileDeleteDescription =>
      'This removes your account and your memberships. Type your display name to confirm.';

  @override
  String get profileDeleteInputLabel => 'Display name';

  @override
  String get profileDeleting => 'Deleting…';

  @override
  String get profileSoleTeamOwnerGuidance =>
      'Add another active owner to each team or delete the team first, then delete your account.';

  @override
  String get notFoundTitle => 'Page not found';

  @override
  String get notFoundBody => 'The page you asked for does not exist.';

  @override
  String get pendingTitle => 'Waiting for approval';

  @override
  String get pendingBody =>
      'An administrator needs to approve your account before you can use axon.';

  @override
  String get pendingTeamsTitle => 'Teams you have joined';

  @override
  String get pendingTeamsEmpty => 'You have not joined a team yet.';

  @override
  String get pendingCheckStatus => 'Check status';

  @override
  String get pendingCheckingStatus => 'Checking status…';

  @override
  String get pendingStillPending =>
      'Your account is still waiting for approval.';

  @override
  String get pendingHaveInvite => 'I have an invite';

  @override
  String pendingJoined(String team) {
    return 'You joined $team.';
  }

  @override
  String get disabledTitle => 'Account disabled';

  @override
  String get disabledBody =>
      'Your account has been disabled. Ask an administrator to re-enable it.';

  @override
  String get bootstrapLoading => 'Starting axon…';

  @override
  String get bootstrapErrorTitle => 'axon could not start';

  @override
  String get bootstrapErrorBody =>
      'The client could not load its configuration.';

  @override
  String get themeLabel => 'Theme';

  @override
  String get themeSystem => 'System';

  @override
  String get themeLight => 'Light';

  @override
  String get themeDark => 'Dark';

  @override
  String get statusActive => 'active';

  @override
  String get statusPending => 'pending';

  @override
  String get statusDisabled => 'disabled';

  @override
  String get statusUnknown => 'unknown';

  @override
  String get roleUnknown => 'unknown';

  @override
  String get commonRetry => 'Retry';

  @override
  String get commonClose => 'Close';

  @override
  String get commonCancel => 'Cancel';

  @override
  String get commonSave => 'Save';

  @override
  String get commonSaving => 'Saving…';

  @override
  String get commonCopy => 'Copy';

  @override
  String get commonCopied => 'Copied';

  @override
  String get commonCopyFailed => 'Copy failed';

  @override
  String get commonNever => 'Never';

  @override
  String get commonPrevious => 'Previous';

  @override
  String get commonNext => 'Next';

  @override
  String commonShowingRange(String start, String end, String total) {
    return '$start–$end of $total';
  }

  @override
  String get commonLoading => 'Loading…';

  @override
  String get authInviteDropped =>
      'The invite was not kept when the server changed. Open the invite link again.';

  @override
  String get authServerUrl => 'Server';

  @override
  String get authChangeServer => 'Change';

  @override
  String get authServerDialogTitle => 'Change server';

  @override
  String get authServerDialogDescription =>
      'Enter the URL of the axon server to use.';

  @override
  String get authServerPlaceholder => 'https://axon.example';

  @override
  String get authServerInvalid =>
      'Enter a valid https URL (http is allowed only for a loopback host).';

  @override
  String get authServerUnreachable =>
      'axon could not be reached at that address.';

  @override
  String get authUnsupportedMode =>
      'This server uses a sign-in method that this version of the app does not support. Update the app, or change the server.';

  @override
  String get authChangeServerUrl => 'Change server URL';
}
