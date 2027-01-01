// ignore_for_file: deprecated_member_use
import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:intl/intl.dart' as intl;

import 'app_localizations_en.dart';

// ignore_for_file: type=lint

/// Callers can lookup localized strings with an instance of AppLocalizations
/// returned by `AppLocalizations.of(context)`.
///
/// Applications need to include `AppLocalizations.delegate()` in their app's
/// `localizationDelegates` list, and the locales they support in the app's
/// `supportedLocales` list. For example:
///
/// ```dart
/// import 'generated/app_localizations.dart';
///
/// return MaterialApp(
///   localizationsDelegates: AppLocalizations.localizationsDelegates,
///   supportedLocales: AppLocalizations.supportedLocales,
///   home: MyApplicationHome(),
/// );
/// ```
///
/// ## Update pubspec.yaml
///
/// Please make sure to update your pubspec.yaml to include the following
/// packages:
///
/// ```yaml
/// dependencies:
///   # Internationalization support.
///   flutter_localizations:
///     sdk: flutter
///   intl: any # Use the pinned version from flutter_localizations
///
///   # Rest of dependencies
/// ```
///
/// ## iOS Applications
///
/// iOS applications define key application metadata, including supported
/// locales, in an Info.plist file that is built into the application bundle.
/// To configure the locales supported by your app, you’ll need to edit this
/// file.
///
/// First, open your project’s ios/Runner.xcworkspace Xcode workspace file.
/// Then, in the Project Navigator, open the Info.plist file under the Runner
/// project’s Runner folder.
///
/// Next, select the Information Property List item, select Add Item from the
/// Editor menu, then select Localizations from the pop-up menu.
///
/// Select and expand the newly-created Localizations item then, for each
/// locale your application supports, add a new item and select the locale
/// you wish to add from the pop-up menu in the Value field. This list should
/// be consistent with the languages listed in the AppLocalizations.supportedLocales
/// property.
abstract class AppLocalizations {
  AppLocalizations(String locale)
    : localeName = intl.Intl.canonicalizedLocale(locale.toString());

  final String localeName;

  static AppLocalizations? of(BuildContext context) {
    return Localizations.of<AppLocalizations>(context, AppLocalizations);
  }

  static const LocalizationsDelegate<AppLocalizations> delegate =
      _AppLocalizationsDelegate();

  /// A list of this localizations delegate along with the default localizations
  /// delegates.
  ///
  /// Returns a list of localizations delegates containing this delegate along with
  /// GlobalMaterialLocalizations.delegate, GlobalCupertinoLocalizations.delegate,
  /// and GlobalWidgetsLocalizations.delegate.
  ///
  /// Additional delegates can be added by appending to this list in
  /// MaterialApp. This list does not have to be used at all if a custom list
  /// of delegates is preferred or required.
  static const List<LocalizationsDelegate<dynamic>> localizationsDelegates =
      <LocalizationsDelegate<dynamic>>[
        delegate,
        GlobalMaterialLocalizations.delegate,
        GlobalCupertinoLocalizations.delegate,
        GlobalWidgetsLocalizations.delegate,
      ];

  /// A list of this localizations delegate's supported locales.
  static const List<Locale> supportedLocales = <Locale>[Locale('en')];

  /// No description provided for @errorsBadRequest.
  ///
  /// In en, this message translates to:
  /// **'The request could not be read. Check what was sent and try again.'**
  String get errorsBadRequest;

  /// No description provided for @errorsHeaderNotAllowed.
  ///
  /// In en, this message translates to:
  /// **'That header cannot be used with this credential.'**
  String get errorsHeaderNotAllowed;

  /// No description provided for @errorsUnauthenticated.
  ///
  /// In en, this message translates to:
  /// **'Your session is not valid. Sign in again.'**
  String get errorsUnauthenticated;

  /// No description provided for @errorsAccountPending.
  ///
  /// In en, this message translates to:
  /// **'Your account is waiting for approval.'**
  String get errorsAccountPending;

  /// No description provided for @errorsAccountDisabled.
  ///
  /// In en, this message translates to:
  /// **'Your account has been disabled. Ask an administrator to re-enable it.'**
  String get errorsAccountDisabled;

  /// No description provided for @errorsForbidden.
  ///
  /// In en, this message translates to:
  /// **'You do not have permission to do that.'**
  String get errorsForbidden;

  /// No description provided for @errorsGatewayTokenNotAllowed.
  ///
  /// In en, this message translates to:
  /// **'A gateway token cannot be used for this action. Sign in as a user instead.'**
  String get errorsGatewayTokenNotAllowed;

  /// No description provided for @errorsNotFound.
  ///
  /// In en, this message translates to:
  /// **'The item was not found. It may have been removed.'**
  String get errorsNotFound;

  /// No description provided for @errorsMethodNotAllowed.
  ///
  /// In en, this message translates to:
  /// **'That action is not supported here.'**
  String get errorsMethodNotAllowed;

  /// No description provided for @errorsConflict.
  ///
  /// In en, this message translates to:
  /// **'That change conflicts with the current state. Reload and try again.'**
  String get errorsConflict;

  /// No description provided for @errorsLastAdmin.
  ///
  /// In en, this message translates to:
  /// **'axon needs at least one active administrator.'**
  String get errorsLastAdmin;

  /// No description provided for @errorsLastTeamOwner.
  ///
  /// In en, this message translates to:
  /// **'A team needs at least one owner.'**
  String get errorsLastTeamOwner;

  /// No description provided for @errorsSoleTeamOwner.
  ///
  /// In en, this message translates to:
  /// **'This user is the only active owner of one or more teams.'**
  String get errorsSoleTeamOwner;

  /// No description provided for @errorsTokenLimitReached.
  ///
  /// In en, this message translates to:
  /// **'You have reached the limit of gateway tokens.'**
  String get errorsTokenLimitReached;

  /// No description provided for @errorsPayloadTooLarge.
  ///
  /// In en, this message translates to:
  /// **'The request is too large.'**
  String get errorsPayloadTooLarge;

  /// No description provided for @errorsUnsupportedMediaType.
  ///
  /// In en, this message translates to:
  /// **'That content type is not supported.'**
  String get errorsUnsupportedMediaType;

  /// No description provided for @errorsValidationFailed.
  ///
  /// In en, this message translates to:
  /// **'Some fields need attention. Check them and try again.'**
  String get errorsValidationFailed;

  /// No description provided for @errorsInviteInvalid.
  ///
  /// In en, this message translates to:
  /// **'This invite is not valid or has been revoked.'**
  String get errorsInviteInvalid;

  /// No description provided for @errorsRateLimited.
  ///
  /// In en, this message translates to:
  /// **'Too many requests. Wait a moment and try again.'**
  String get errorsRateLimited;

  /// No description provided for @errorsInternal.
  ///
  /// In en, this message translates to:
  /// **'Something went wrong on the server. Try again.'**
  String get errorsInternal;

  /// No description provided for @errorsServiceUnavailable.
  ///
  /// In en, this message translates to:
  /// **'The service is temporarily unavailable. Try again in a moment.'**
  String get errorsServiceUnavailable;

  /// No description provided for @errorsRequestTimeout.
  ///
  /// In en, this message translates to:
  /// **'The request took too long. Try again.'**
  String get errorsRequestTimeout;

  /// No description provided for @errorsProviderAuthFailed.
  ///
  /// In en, this message translates to:
  /// **'The provider refused this key. Check the key and try again.'**
  String get errorsProviderAuthFailed;

  /// No description provided for @errorsProviderFailed.
  ///
  /// In en, this message translates to:
  /// **'The provider request failed. Try again.'**
  String get errorsProviderFailed;

  /// No description provided for @errorsProviderTimeout.
  ///
  /// In en, this message translates to:
  /// **'The provider took too long. Try again.'**
  String get errorsProviderTimeout;

  /// No description provided for @errorsUnsupportedParameter.
  ///
  /// In en, this message translates to:
  /// **'That request parameter is not supported here.'**
  String get errorsUnsupportedParameter;

  /// No description provided for @errorsContextLengthExceeded.
  ///
  /// In en, this message translates to:
  /// **'The prompt is longer than the model can accept.'**
  String get errorsContextLengthExceeded;

  /// No description provided for @errorsProviderRejected.
  ///
  /// In en, this message translates to:
  /// **'The provider rejected the request.'**
  String get errorsProviderRejected;

  /// No description provided for @errorsModelNotFound.
  ///
  /// In en, this message translates to:
  /// **'That model was not found.'**
  String get errorsModelNotFound;

  /// No description provided for @errorsCapabilityUnsupported.
  ///
  /// In en, this message translates to:
  /// **'The model or provider does not support something this request needs.'**
  String get errorsCapabilityUnsupported;

  /// No description provided for @errorsQuotaExceeded.
  ///
  /// In en, this message translates to:
  /// **'Your quota is used up. Wait for it to reset or ask an administrator.'**
  String get errorsQuotaExceeded;

  /// No description provided for @errorsNoCapableProvider.
  ///
  /// In en, this message translates to:
  /// **'No provider can serve this request right now. Try again later.'**
  String get errorsNoCapableProvider;

  /// No description provided for @errorsNetworkError.
  ///
  /// In en, this message translates to:
  /// **'axon could not be reached. Check your connection and try again.'**
  String get errorsNetworkError;

  /// No description provided for @errorsStorageError.
  ///
  /// In en, this message translates to:
  /// **'axon could not use this device\'s secure storage. Try again.'**
  String get errorsStorageError;

  /// No description provided for @errorsWrongApiKey.
  ///
  /// In en, this message translates to:
  /// **'That key is not valid. Check the key and try again.'**
  String get errorsWrongApiKey;

  /// No description provided for @errorsUnknown.
  ///
  /// In en, this message translates to:
  /// **'Something went wrong. Try again.'**
  String get errorsUnknown;

  /// No description provided for @authSignInTitle.
  ///
  /// In en, this message translates to:
  /// **'Sign in to axon'**
  String get authSignInTitle;

  /// No description provided for @authSignInOidcBody.
  ///
  /// In en, this message translates to:
  /// **'Use your organization account to continue.'**
  String get authSignInOidcBody;

  /// No description provided for @authSignInButton.
  ///
  /// In en, this message translates to:
  /// **'Sign in'**
  String get authSignInButton;

  /// No description provided for @authSigningIn.
  ///
  /// In en, this message translates to:
  /// **'Signing in…'**
  String get authSigningIn;

  /// No description provided for @authSignInFailed.
  ///
  /// In en, this message translates to:
  /// **'Sign-in could not be started. Try again.'**
  String get authSignInFailed;

  /// No description provided for @authApiKeyLabel.
  ///
  /// In en, this message translates to:
  /// **'Local key'**
  String get authApiKeyLabel;

  /// No description provided for @authApiKeyPlaceholder.
  ///
  /// In en, this message translates to:
  /// **'Paste your local key'**
  String get authApiKeyPlaceholder;

  /// No description provided for @authApiKeyHelp.
  ///
  /// In en, this message translates to:
  /// **'The key is kept in this device\'s secure storage and is removed when you sign out.'**
  String get authApiKeyHelp;

  /// No description provided for @authShowSecret.
  ///
  /// In en, this message translates to:
  /// **'Show value'**
  String get authShowSecret;

  /// No description provided for @authHideSecret.
  ///
  /// In en, this message translates to:
  /// **'Hide value'**
  String get authHideSecret;

  /// No description provided for @authSigningOut.
  ///
  /// In en, this message translates to:
  /// **'Signing out…'**
  String get authSigningOut;

  /// No description provided for @authSignOutErrorTitle.
  ///
  /// In en, this message translates to:
  /// **'axon could not sign out'**
  String get authSignOutErrorTitle;

  /// No description provided for @authSignOutErrorBody.
  ///
  /// In en, this message translates to:
  /// **'The session could not be removed from this device. Try again.'**
  String get authSignOutErrorBody;

  /// No description provided for @authCallbackTitle.
  ///
  /// In en, this message translates to:
  /// **'Completing sign-in'**
  String get authCallbackTitle;

  /// No description provided for @authCallbackBody.
  ///
  /// In en, this message translates to:
  /// **'axon is confirming your session.'**
  String get authCallbackBody;

  /// No description provided for @authCallbackFailed.
  ///
  /// In en, this message translates to:
  /// **'Sign-in could not be completed. Try again.'**
  String get authCallbackFailed;

  /// No description provided for @authProfileErrorTitle.
  ///
  /// In en, this message translates to:
  /// **'Your account could not be loaded'**
  String get authProfileErrorTitle;

  /// No description provided for @authSignOut.
  ///
  /// In en, this message translates to:
  /// **'Sign out'**
  String get authSignOut;

  /// No description provided for @authCheckingSession.
  ///
  /// In en, this message translates to:
  /// **'Checking your session…'**
  String get authCheckingSession;

  /// No description provided for @shellPrimaryNavigation.
  ///
  /// In en, this message translates to:
  /// **'Primary navigation'**
  String get shellPrimaryNavigation;

  /// No description provided for @shellAdminNavigation.
  ///
  /// In en, this message translates to:
  /// **'Admin'**
  String get shellAdminNavigation;

  /// No description provided for @shellSidebar.
  ///
  /// In en, this message translates to:
  /// **'Sidebar'**
  String get shellSidebar;

  /// No description provided for @shellOpenSidebar.
  ///
  /// In en, this message translates to:
  /// **'Open sidebar'**
  String get shellOpenSidebar;

  /// No description provided for @shellPinSidebar.
  ///
  /// In en, this message translates to:
  /// **'Pin sidebar'**
  String get shellPinSidebar;

  /// No description provided for @shellUnpinSidebar.
  ///
  /// In en, this message translates to:
  /// **'Unpin sidebar'**
  String get shellUnpinSidebar;

  /// No description provided for @shellResizeSidebar.
  ///
  /// In en, this message translates to:
  /// **'Resize sidebar'**
  String get shellResizeSidebar;

  /// No description provided for @shellHome.
  ///
  /// In en, this message translates to:
  /// **'Home'**
  String get shellHome;

  /// No description provided for @shellTokens.
  ///
  /// In en, this message translates to:
  /// **'Tokens'**
  String get shellTokens;

  /// No description provided for @shellTeams.
  ///
  /// In en, this message translates to:
  /// **'Teams'**
  String get shellTeams;

  /// No description provided for @shellUsers.
  ///
  /// In en, this message translates to:
  /// **'Users'**
  String get shellUsers;

  /// No description provided for @shellAudit.
  ///
  /// In en, this message translates to:
  /// **'Audit'**
  String get shellAudit;

  /// No description provided for @shellProfile.
  ///
  /// In en, this message translates to:
  /// **'Profile'**
  String get shellProfile;

  /// No description provided for @shellMore.
  ///
  /// In en, this message translates to:
  /// **'More'**
  String get shellMore;

  /// No description provided for @shellCloseMenu.
  ///
  /// In en, this message translates to:
  /// **'Close menu'**
  String get shellCloseMenu;

  /// No description provided for @shellAccountMenu.
  ///
  /// In en, this message translates to:
  /// **'{name}, account menu'**
  String shellAccountMenu(String name);

  /// No description provided for @shellUsersPending.
  ///
  /// In en, this message translates to:
  /// **'{label}, {total} pending'**
  String shellUsersPending(String label, String total);

  /// No description provided for @shellMobileNavigation.
  ///
  /// In en, this message translates to:
  /// **'Mobile navigation'**
  String get shellMobileNavigation;

  /// No description provided for @shellRoleMember.
  ///
  /// In en, this message translates to:
  /// **'member'**
  String get shellRoleMember;

  /// No description provided for @shellRoleAdmin.
  ///
  /// In en, this message translates to:
  /// **'admin'**
  String get shellRoleAdmin;

  /// No description provided for @shellRoleOwner.
  ///
  /// In en, this message translates to:
  /// **'owner'**
  String get shellRoleOwner;

  /// No description provided for @homeTitle.
  ///
  /// In en, this message translates to:
  /// **'Home'**
  String get homeTitle;

  /// No description provided for @homeBody.
  ///
  /// In en, this message translates to:
  /// **'Your account at a glance. Create a gateway token or a team to get started.'**
  String get homeBody;

  /// No description provided for @homeNextSteps.
  ///
  /// In en, this message translates to:
  /// **'Next steps'**
  String get homeNextSteps;

  /// No description provided for @homeCreateToken.
  ///
  /// In en, this message translates to:
  /// **'Create a gateway token'**
  String get homeCreateToken;

  /// No description provided for @homeCreateTeam.
  ///
  /// In en, this message translates to:
  /// **'Create a team'**
  String get homeCreateTeam;

  /// No description provided for @homeName.
  ///
  /// In en, this message translates to:
  /// **'Name'**
  String get homeName;

  /// No description provided for @homeEmail.
  ///
  /// In en, this message translates to:
  /// **'Email'**
  String get homeEmail;

  /// No description provided for @homeRole.
  ///
  /// In en, this message translates to:
  /// **'Role'**
  String get homeRole;

  /// No description provided for @homeStatus.
  ///
  /// In en, this message translates to:
  /// **'Status'**
  String get homeStatus;

  /// No description provided for @homeAuthMode.
  ///
  /// In en, this message translates to:
  /// **'Auth mode'**
  String get homeAuthMode;

  /// No description provided for @homeTeams.
  ///
  /// In en, this message translates to:
  /// **'Teams'**
  String get homeTeams;

  /// No description provided for @homeLocalKey.
  ///
  /// In en, this message translates to:
  /// **'Local key'**
  String get homeLocalKey;

  /// No description provided for @tokensTitle.
  ///
  /// In en, this message translates to:
  /// **'Tokens'**
  String get tokensTitle;

  /// No description provided for @tokensDescription.
  ///
  /// In en, this message translates to:
  /// **'Gateway tokens are accepted only on the /v1/* front doors.'**
  String get tokensDescription;

  /// No description provided for @tokensCreate.
  ///
  /// In en, this message translates to:
  /// **'Create token'**
  String get tokensCreate;

  /// No description provided for @tokensColumnsName.
  ///
  /// In en, this message translates to:
  /// **'Name'**
  String get tokensColumnsName;

  /// No description provided for @tokensColumnsOwner.
  ///
  /// In en, this message translates to:
  /// **'Owner'**
  String get tokensColumnsOwner;

  /// No description provided for @tokensColumnsToken.
  ///
  /// In en, this message translates to:
  /// **'Token'**
  String get tokensColumnsToken;

  /// No description provided for @tokensColumnsExpires.
  ///
  /// In en, this message translates to:
  /// **'Expires'**
  String get tokensColumnsExpires;

  /// No description provided for @tokensColumnsLastUsed.
  ///
  /// In en, this message translates to:
  /// **'Last used'**
  String get tokensColumnsLastUsed;

  /// No description provided for @tokensColumnsActions.
  ///
  /// In en, this message translates to:
  /// **'Actions'**
  String get tokensColumnsActions;

  /// No description provided for @tokensExpired.
  ///
  /// In en, this message translates to:
  /// **'Expired'**
  String get tokensExpired;

  /// No description provided for @tokensRevoke.
  ///
  /// In en, this message translates to:
  /// **'Revoke'**
  String get tokensRevoke;

  /// No description provided for @tokensLoading.
  ///
  /// In en, this message translates to:
  /// **'Loading tokens…'**
  String get tokensLoading;

  /// No description provided for @tokensEmpty.
  ///
  /// In en, this message translates to:
  /// **'No gateway tokens yet.'**
  String get tokensEmpty;

  /// No description provided for @tokensCreateTitle.
  ///
  /// In en, this message translates to:
  /// **'Create token'**
  String get tokensCreateTitle;

  /// No description provided for @tokensCreateDescription.
  ///
  /// In en, this message translates to:
  /// **'Choose an owner, give the token a name, and choose when it expires.'**
  String get tokensCreateDescription;

  /// No description provided for @tokensNameLabel.
  ///
  /// In en, this message translates to:
  /// **'Name'**
  String get tokensNameLabel;

  /// No description provided for @tokensOwnerLabel.
  ///
  /// In en, this message translates to:
  /// **'Owner'**
  String get tokensOwnerLabel;

  /// No description provided for @tokensOwnerPersonal.
  ///
  /// In en, this message translates to:
  /// **'Personal'**
  String get tokensOwnerPersonal;

  /// No description provided for @tokensNamePlaceholder.
  ///
  /// In en, this message translates to:
  /// **'ci-runner'**
  String get tokensNamePlaceholder;

  /// No description provided for @tokensNameHelp.
  ///
  /// In en, this message translates to:
  /// **'1 to 100 characters.'**
  String get tokensNameHelp;

  /// No description provided for @tokensNameError.
  ///
  /// In en, this message translates to:
  /// **'Enter a name of 1 to 100 characters.'**
  String get tokensNameError;

  /// No description provided for @tokensExpiryLabel.
  ///
  /// In en, this message translates to:
  /// **'Expiry'**
  String get tokensExpiryLabel;

  /// No description provided for @tokensExpiryNever.
  ///
  /// In en, this message translates to:
  /// **'Never'**
  String get tokensExpiryNever;

  /// No description provided for @tokensExpiry30d.
  ///
  /// In en, this message translates to:
  /// **'30 days'**
  String get tokensExpiry30d;

  /// No description provided for @tokensExpiry90d.
  ///
  /// In en, this message translates to:
  /// **'90 days'**
  String get tokensExpiry90d;

  /// No description provided for @tokensExpiry365d.
  ///
  /// In en, this message translates to:
  /// **'365 days'**
  String get tokensExpiry365d;

  /// No description provided for @tokensExpiryCustom.
  ///
  /// In en, this message translates to:
  /// **'Custom'**
  String get tokensExpiryCustom;

  /// No description provided for @tokensCustomExpiryLabel.
  ///
  /// In en, this message translates to:
  /// **'Custom expiry'**
  String get tokensCustomExpiryLabel;

  /// No description provided for @tokensCustomExpiryPick.
  ///
  /// In en, this message translates to:
  /// **'Choose date and time'**
  String get tokensCustomExpiryPick;

  /// No description provided for @tokensCustomExpiryError.
  ///
  /// In en, this message translates to:
  /// **'Choose a time in the future.'**
  String get tokensCustomExpiryError;

  /// No description provided for @tokensCreating.
  ///
  /// In en, this message translates to:
  /// **'Creating…'**
  String get tokensCreating;

  /// No description provided for @tokensRevealTitle.
  ///
  /// In en, this message translates to:
  /// **'Token created'**
  String get tokensRevealTitle;

  /// No description provided for @tokensRevealOnce.
  ///
  /// In en, this message translates to:
  /// **'Shown once'**
  String get tokensRevealOnce;

  /// No description provided for @tokensRevealWarning.
  ///
  /// In en, this message translates to:
  /// **'Copy this token now. It will not be shown again.'**
  String get tokensRevealWarning;

  /// No description provided for @tokensDone.
  ///
  /// In en, this message translates to:
  /// **'Done'**
  String get tokensDone;

  /// No description provided for @tokensRevokeTitle.
  ///
  /// In en, this message translates to:
  /// **'Revoke token'**
  String get tokensRevokeTitle;

  /// No description provided for @tokensRevokeDescription.
  ///
  /// In en, this message translates to:
  /// **'Revoke “{name}” ({prefix})? Requests using it stop working at once.'**
  String tokensRevokeDescription(String name, String prefix);

  /// No description provided for @tokensRevoking.
  ///
  /// In en, this message translates to:
  /// **'Revoking…'**
  String get tokensRevoking;

  /// No description provided for @tokensRevoked.
  ///
  /// In en, this message translates to:
  /// **'Revoked “{name}”.'**
  String tokensRevoked(String name);

  /// No description provided for @teamsTitle.
  ///
  /// In en, this message translates to:
  /// **'Teams'**
  String get teamsTitle;

  /// No description provided for @teamsDescription.
  ///
  /// In en, this message translates to:
  /// **'Teams you belong to.'**
  String get teamsDescription;

  /// No description provided for @teamsCreate.
  ///
  /// In en, this message translates to:
  /// **'Create team'**
  String get teamsCreate;

  /// No description provided for @teamsCreateTitle.
  ///
  /// In en, this message translates to:
  /// **'Create team'**
  String get teamsCreateTitle;

  /// No description provided for @teamsCreateDescription.
  ///
  /// In en, this message translates to:
  /// **'Give the new team a name. You will be its owner.'**
  String get teamsCreateDescription;

  /// No description provided for @teamsTeamName.
  ///
  /// In en, this message translates to:
  /// **'Team name'**
  String get teamsTeamName;

  /// No description provided for @teamsNameError.
  ///
  /// In en, this message translates to:
  /// **'Enter a name of 1 to 100 characters.'**
  String get teamsNameError;

  /// No description provided for @teamsCreating.
  ///
  /// In en, this message translates to:
  /// **'Creating…'**
  String get teamsCreating;

  /// No description provided for @teamsColumnsTeam.
  ///
  /// In en, this message translates to:
  /// **'Team'**
  String get teamsColumnsTeam;

  /// No description provided for @teamsColumnsRole.
  ///
  /// In en, this message translates to:
  /// **'Role'**
  String get teamsColumnsRole;

  /// No description provided for @teamsColumnsCreated.
  ///
  /// In en, this message translates to:
  /// **'Created'**
  String get teamsColumnsCreated;

  /// No description provided for @teamsColumnsName.
  ///
  /// In en, this message translates to:
  /// **'Name'**
  String get teamsColumnsName;

  /// No description provided for @teamsColumnsEmail.
  ///
  /// In en, this message translates to:
  /// **'Email'**
  String get teamsColumnsEmail;

  /// No description provided for @teamsColumnsStatus.
  ///
  /// In en, this message translates to:
  /// **'Status'**
  String get teamsColumnsStatus;

  /// No description provided for @teamsColumnsJoined.
  ///
  /// In en, this message translates to:
  /// **'Joined'**
  String get teamsColumnsJoined;

  /// No description provided for @teamsColumnsExpires.
  ///
  /// In en, this message translates to:
  /// **'Expires'**
  String get teamsColumnsExpires;

  /// No description provided for @teamsColumnsActions.
  ///
  /// In en, this message translates to:
  /// **'Actions'**
  String get teamsColumnsActions;

  /// No description provided for @teamsLoading.
  ///
  /// In en, this message translates to:
  /// **'Loading teams…'**
  String get teamsLoading;

  /// No description provided for @teamsLoadingDetail.
  ///
  /// In en, this message translates to:
  /// **'Loading team…'**
  String get teamsLoadingDetail;

  /// No description provided for @teamsEmpty.
  ///
  /// In en, this message translates to:
  /// **'No teams yet.'**
  String get teamsEmpty;

  /// No description provided for @teamsBack.
  ///
  /// In en, this message translates to:
  /// **'Back to teams'**
  String get teamsBack;

  /// No description provided for @teamsRename.
  ///
  /// In en, this message translates to:
  /// **'Rename'**
  String get teamsRename;

  /// No description provided for @teamsRenameTitle.
  ///
  /// In en, this message translates to:
  /// **'Rename team'**
  String get teamsRenameTitle;

  /// No description provided for @teamsRenameDescription.
  ///
  /// In en, this message translates to:
  /// **'Everyone in the team sees the new name.'**
  String get teamsRenameDescription;

  /// No description provided for @teamsJoinWithInvite.
  ///
  /// In en, this message translates to:
  /// **'Join with invite'**
  String get teamsJoinWithInvite;

  /// No description provided for @teamsInviteMember.
  ///
  /// In en, this message translates to:
  /// **'Invite member'**
  String get teamsInviteMember;

  /// No description provided for @teamsInviteTitle.
  ///
  /// In en, this message translates to:
  /// **'Invite member'**
  String get teamsInviteTitle;

  /// No description provided for @teamsInviteDescription.
  ///
  /// In en, this message translates to:
  /// **'Create an invite link for a new member.'**
  String get teamsInviteDescription;

  /// No description provided for @teamsEmailLabel.
  ///
  /// In en, this message translates to:
  /// **'Email'**
  String get teamsEmailLabel;

  /// No description provided for @teamsEmailHelp.
  ///
  /// In en, this message translates to:
  /// **'Leave blank for anyone with the link.'**
  String get teamsEmailHelp;

  /// No description provided for @teamsCreateInvite.
  ///
  /// In en, this message translates to:
  /// **'Create invite'**
  String get teamsCreateInvite;

  /// No description provided for @teamsInviteCreatedTitle.
  ///
  /// In en, this message translates to:
  /// **'Invite created'**
  String get teamsInviteCreatedTitle;

  /// No description provided for @teamsInviteWarning.
  ///
  /// In en, this message translates to:
  /// **'Copy this invite link now. It will not be shown again.'**
  String get teamsInviteWarning;

  /// No description provided for @teamsShownOnce.
  ///
  /// In en, this message translates to:
  /// **'Shown once'**
  String get teamsShownOnce;

  /// No description provided for @teamsDone.
  ///
  /// In en, this message translates to:
  /// **'Done'**
  String get teamsDone;

  /// No description provided for @teamsMembersTitle.
  ///
  /// In en, this message translates to:
  /// **'Members'**
  String get teamsMembersTitle;

  /// No description provided for @teamsMakeOwner.
  ///
  /// In en, this message translates to:
  /// **'Make owner'**
  String get teamsMakeOwner;

  /// No description provided for @teamsMakeOwnerNeedsActive.
  ///
  /// In en, this message translates to:
  /// **'Only an active user can become an owner.'**
  String get teamsMakeOwnerNeedsActive;

  /// No description provided for @teamsMakeMember.
  ///
  /// In en, this message translates to:
  /// **'Make member'**
  String get teamsMakeMember;

  /// No description provided for @teamsMakeMemberTitle.
  ///
  /// In en, this message translates to:
  /// **'Make member'**
  String get teamsMakeMemberTitle;

  /// No description provided for @teamsDemoteDescription.
  ///
  /// In en, this message translates to:
  /// **'Make {name} a member of {team}?'**
  String teamsDemoteDescription(String name, String team);

  /// No description provided for @teamsRemove.
  ///
  /// In en, this message translates to:
  /// **'Remove'**
  String get teamsRemove;

  /// No description provided for @teamsRemoveTitle.
  ///
  /// In en, this message translates to:
  /// **'Remove member'**
  String get teamsRemoveTitle;

  /// No description provided for @teamsRemoveDescription.
  ///
  /// In en, this message translates to:
  /// **'Remove {name} from {team}?'**
  String teamsRemoveDescription(String name, String team);

  /// No description provided for @teamsRemoving.
  ///
  /// In en, this message translates to:
  /// **'Removing…'**
  String get teamsRemoving;

  /// No description provided for @teamsOpenInvitesTitle.
  ///
  /// In en, this message translates to:
  /// **'Open invites'**
  String get teamsOpenInvitesTitle;

  /// No description provided for @teamsInvitesLoading.
  ///
  /// In en, this message translates to:
  /// **'Loading invites…'**
  String get teamsInvitesLoading;

  /// No description provided for @teamsInvitesEmpty.
  ///
  /// In en, this message translates to:
  /// **'No open invites.'**
  String get teamsInvitesEmpty;

  /// No description provided for @teamsAnyoneWithLink.
  ///
  /// In en, this message translates to:
  /// **'Anyone with the link'**
  String get teamsAnyoneWithLink;

  /// No description provided for @teamsRevoke.
  ///
  /// In en, this message translates to:
  /// **'Revoke'**
  String get teamsRevoke;

  /// No description provided for @teamsRevokeInviteTitle.
  ///
  /// In en, this message translates to:
  /// **'Revoke invite'**
  String get teamsRevokeInviteTitle;

  /// No description provided for @teamsRevokeInviteDescription.
  ///
  /// In en, this message translates to:
  /// **'Revoke the invite for {who}? The link stops working at once.'**
  String teamsRevokeInviteDescription(String who);

  /// No description provided for @teamsRevoking.
  ///
  /// In en, this message translates to:
  /// **'Revoking…'**
  String get teamsRevoking;

  /// No description provided for @teamsLeave.
  ///
  /// In en, this message translates to:
  /// **'Leave team'**
  String get teamsLeave;

  /// No description provided for @teamsLeaveTitle.
  ///
  /// In en, this message translates to:
  /// **'Leave team'**
  String get teamsLeaveTitle;

  /// No description provided for @teamsLeaveDescription.
  ///
  /// In en, this message translates to:
  /// **'Leave {team}? You lose access to it at once.'**
  String teamsLeaveDescription(String team);

  /// No description provided for @teamsLeaving.
  ///
  /// In en, this message translates to:
  /// **'Leaving…'**
  String get teamsLeaving;

  /// No description provided for @teamsDangerTitle.
  ///
  /// In en, this message translates to:
  /// **'Danger zone'**
  String get teamsDangerTitle;

  /// No description provided for @teamsDeleteBody.
  ///
  /// In en, this message translates to:
  /// **'Deleting the team removes its members, invites and resources. This cannot be undone.'**
  String get teamsDeleteBody;

  /// No description provided for @teamsDeleteTeam.
  ///
  /// In en, this message translates to:
  /// **'Delete team'**
  String get teamsDeleteTeam;

  /// No description provided for @teamsDeleteTitle.
  ///
  /// In en, this message translates to:
  /// **'Delete team'**
  String get teamsDeleteTitle;

  /// No description provided for @teamsDeleteDescription.
  ///
  /// In en, this message translates to:
  /// **'Delete {name} and everything it owns? Type the team name to confirm.'**
  String teamsDeleteDescription(String name);

  /// No description provided for @teamsDeleting.
  ///
  /// In en, this message translates to:
  /// **'Deleting…'**
  String get teamsDeleting;

  /// No description provided for @inviteTitle.
  ///
  /// In en, this message translates to:
  /// **'Join a team'**
  String get inviteTitle;

  /// No description provided for @inviteDescription.
  ///
  /// In en, this message translates to:
  /// **'Open an invite link or paste the code you received.'**
  String get inviteDescription;

  /// No description provided for @inviteDialogDescription.
  ///
  /// In en, this message translates to:
  /// **'Paste the invite link or code to see the team you are joining.'**
  String get inviteDialogDescription;

  /// No description provided for @inviteCodeLabel.
  ///
  /// In en, this message translates to:
  /// **'Invite link or code'**
  String get inviteCodeLabel;

  /// No description provided for @inviteCodePlaceholder.
  ///
  /// In en, this message translates to:
  /// **'https://…/invite#… or a code'**
  String get inviteCodePlaceholder;

  /// No description provided for @inviteCodeHelp.
  ///
  /// In en, this message translates to:
  /// **'Paste the full invite link or just the code.'**
  String get inviteCodeHelp;

  /// No description provided for @inviteCodeError.
  ///
  /// In en, this message translates to:
  /// **'Enter an invite link or code.'**
  String get inviteCodeError;

  /// No description provided for @inviteCheck.
  ///
  /// In en, this message translates to:
  /// **'Check invite'**
  String get inviteCheck;

  /// No description provided for @inviteChecking.
  ///
  /// In en, this message translates to:
  /// **'Checking…'**
  String get inviteChecking;

  /// No description provided for @inviteCheckingInvite.
  ///
  /// In en, this message translates to:
  /// **'Checking invite…'**
  String get inviteCheckingInvite;

  /// No description provided for @inviteConfirmTitle.
  ///
  /// In en, this message translates to:
  /// **'Confirm invite'**
  String get inviteConfirmTitle;

  /// No description provided for @inviteTeamLabel.
  ///
  /// In en, this message translates to:
  /// **'Team'**
  String get inviteTeamLabel;

  /// No description provided for @inviteExpires.
  ///
  /// In en, this message translates to:
  /// **'The invite expires {date}.'**
  String inviteExpires(String date);

  /// No description provided for @inviteJoin.
  ///
  /// In en, this message translates to:
  /// **'Join team'**
  String get inviteJoin;

  /// No description provided for @inviteJoining.
  ///
  /// In en, this message translates to:
  /// **'Joining…'**
  String get inviteJoining;

  /// No description provided for @inviteOpenInApp.
  ///
  /// In en, this message translates to:
  /// **'Open in the app'**
  String get inviteOpenInApp;

  /// No description provided for @inviteCancel.
  ///
  /// In en, this message translates to:
  /// **'Cancel'**
  String get inviteCancel;

  /// No description provided for @adminUsersTitle.
  ///
  /// In en, this message translates to:
  /// **'Users'**
  String get adminUsersTitle;

  /// No description provided for @adminUsersDescription.
  ///
  /// In en, this message translates to:
  /// **'Search, filter and manage the users of this deployment.'**
  String get adminUsersDescription;

  /// No description provided for @adminUsersSearchLabel.
  ///
  /// In en, this message translates to:
  /// **'Search users'**
  String get adminUsersSearchLabel;

  /// No description provided for @adminUsersSearchPlaceholder.
  ///
  /// In en, this message translates to:
  /// **'Search name or email'**
  String get adminUsersSearchPlaceholder;

  /// No description provided for @adminUsersStatusFilter.
  ///
  /// In en, this message translates to:
  /// **'Status filter'**
  String get adminUsersStatusFilter;

  /// No description provided for @adminUsersFilterAll.
  ///
  /// In en, this message translates to:
  /// **'All'**
  String get adminUsersFilterAll;

  /// No description provided for @adminUsersFilterPending.
  ///
  /// In en, this message translates to:
  /// **'Pending'**
  String get adminUsersFilterPending;

  /// No description provided for @adminUsersFilterActive.
  ///
  /// In en, this message translates to:
  /// **'Active'**
  String get adminUsersFilterActive;

  /// No description provided for @adminUsersFilterDisabled.
  ///
  /// In en, this message translates to:
  /// **'Disabled'**
  String get adminUsersFilterDisabled;

  /// No description provided for @adminUsersLoading.
  ///
  /// In en, this message translates to:
  /// **'Loading users…'**
  String get adminUsersLoading;

  /// No description provided for @adminUsersEmpty.
  ///
  /// In en, this message translates to:
  /// **'No users match these filters.'**
  String get adminUsersEmpty;

  /// No description provided for @adminUsersColumnsUser.
  ///
  /// In en, this message translates to:
  /// **'User'**
  String get adminUsersColumnsUser;

  /// No description provided for @adminUsersColumnsRole.
  ///
  /// In en, this message translates to:
  /// **'Role'**
  String get adminUsersColumnsRole;

  /// No description provided for @adminUsersColumnsStatus.
  ///
  /// In en, this message translates to:
  /// **'Status'**
  String get adminUsersColumnsStatus;

  /// No description provided for @adminUsersColumnsLastSeen.
  ///
  /// In en, this message translates to:
  /// **'Last seen'**
  String get adminUsersColumnsLastSeen;

  /// No description provided for @adminUsersColumnsActions.
  ///
  /// In en, this message translates to:
  /// **'Actions'**
  String get adminUsersColumnsActions;

  /// No description provided for @adminUsersApprove.
  ///
  /// In en, this message translates to:
  /// **'Approve'**
  String get adminUsersApprove;

  /// No description provided for @adminUsersApproving.
  ///
  /// In en, this message translates to:
  /// **'Approving…'**
  String get adminUsersApproving;

  /// No description provided for @adminUsersDetails.
  ///
  /// In en, this message translates to:
  /// **'Details'**
  String get adminUsersDetails;

  /// No description provided for @adminUsersOwnerlessTitle.
  ///
  /// In en, this message translates to:
  /// **'Teams without an active owner'**
  String get adminUsersOwnerlessTitle;

  /// No description provided for @adminUsersNoOwner.
  ///
  /// In en, this message translates to:
  /// **'No owner'**
  String get adminUsersNoOwner;

  /// No description provided for @adminUsersMakeOwner.
  ///
  /// In en, this message translates to:
  /// **'Make owner'**
  String get adminUsersMakeOwner;

  /// No description provided for @adminUsersRemoveOwner.
  ///
  /// In en, this message translates to:
  /// **'Remove as owner'**
  String get adminUsersRemoveOwner;

  /// No description provided for @adminUsersRemoveOwnerTitle.
  ///
  /// In en, this message translates to:
  /// **'Remove as owner'**
  String get adminUsersRemoveOwnerTitle;

  /// No description provided for @adminUsersRemoveOwnerDescription.
  ///
  /// In en, this message translates to:
  /// **'Remove {name} as an owner of {team}?'**
  String adminUsersRemoveOwnerDescription(String name, String team);

  /// No description provided for @adminUsersDeleteTeam.
  ///
  /// In en, this message translates to:
  /// **'Delete team'**
  String get adminUsersDeleteTeam;

  /// No description provided for @adminUsersDeleteTeamTitle.
  ///
  /// In en, this message translates to:
  /// **'Delete team'**
  String get adminUsersDeleteTeamTitle;

  /// No description provided for @adminUsersDeleteTeamDescription.
  ///
  /// In en, this message translates to:
  /// **'Delete {name} and everything it owns? Type the team name to confirm.'**
  String adminUsersDeleteTeamDescription(String name);

  /// No description provided for @adminUsersTeamName.
  ///
  /// In en, this message translates to:
  /// **'Team name'**
  String get adminUsersTeamName;

  /// No description provided for @adminUsersDeleting.
  ///
  /// In en, this message translates to:
  /// **'Deleting…'**
  String get adminUsersDeleting;

  /// No description provided for @adminUsersLocalUserOwns.
  ///
  /// In en, this message translates to:
  /// **'The local user of api_key mode owns this team, so only an owner made here can delete it.'**
  String get adminUsersLocalUserOwns;

  /// No description provided for @adminUsersDetailTitle.
  ///
  /// In en, this message translates to:
  /// **'User details'**
  String get adminUsersDetailTitle;

  /// No description provided for @adminUsersDetailDescription.
  ///
  /// In en, this message translates to:
  /// **'The account, its role and its teams.'**
  String get adminUsersDetailDescription;

  /// No description provided for @adminUsersLoadingUser.
  ///
  /// In en, this message translates to:
  /// **'Loading user…'**
  String get adminUsersLoadingUser;

  /// No description provided for @adminUsersUserId.
  ///
  /// In en, this message translates to:
  /// **'User ID'**
  String get adminUsersUserId;

  /// No description provided for @adminUsersEmail.
  ///
  /// In en, this message translates to:
  /// **'Email'**
  String get adminUsersEmail;

  /// No description provided for @adminUsersEmailVerified.
  ///
  /// In en, this message translates to:
  /// **'Verified'**
  String get adminUsersEmailVerified;

  /// No description provided for @adminUsersEmailUnverified.
  ///
  /// In en, this message translates to:
  /// **'Not verified'**
  String get adminUsersEmailUnverified;

  /// No description provided for @adminUsersRole.
  ///
  /// In en, this message translates to:
  /// **'Role'**
  String get adminUsersRole;

  /// No description provided for @adminUsersStatus.
  ///
  /// In en, this message translates to:
  /// **'Status'**
  String get adminUsersStatus;

  /// No description provided for @adminUsersCreated.
  ///
  /// In en, this message translates to:
  /// **'Created'**
  String get adminUsersCreated;

  /// No description provided for @adminUsersLastSeen.
  ///
  /// In en, this message translates to:
  /// **'Last seen'**
  String get adminUsersLastSeen;

  /// No description provided for @adminUsersViewAudit.
  ///
  /// In en, this message translates to:
  /// **'View audit log'**
  String get adminUsersViewAudit;

  /// No description provided for @adminUsersTeamsTitle.
  ///
  /// In en, this message translates to:
  /// **'Teams'**
  String get adminUsersTeamsTitle;

  /// No description provided for @adminUsersTeamsEmpty.
  ///
  /// In en, this message translates to:
  /// **'No teams yet.'**
  String get adminUsersTeamsEmpty;

  /// No description provided for @adminUsersInvitedBy.
  ///
  /// In en, this message translates to:
  /// **'Invited by'**
  String get adminUsersInvitedBy;

  /// No description provided for @adminUsersUnknownInviter.
  ///
  /// In en, this message translates to:
  /// **'Unknown or removed user'**
  String get adminUsersUnknownInviter;

  /// No description provided for @adminUsersInviterUnavailable.
  ///
  /// In en, this message translates to:
  /// **'Name could not be loaded'**
  String get adminUsersInviterUnavailable;

  /// No description provided for @adminUsersReenable.
  ///
  /// In en, this message translates to:
  /// **'Re-enable'**
  String get adminUsersReenable;

  /// No description provided for @adminUsersDisable.
  ///
  /// In en, this message translates to:
  /// **'Disable user'**
  String get adminUsersDisable;

  /// No description provided for @adminUsersDisableTitle.
  ///
  /// In en, this message translates to:
  /// **'Disable user'**
  String get adminUsersDisableTitle;

  /// No description provided for @adminUsersDisableDescription.
  ///
  /// In en, this message translates to:
  /// **'Disable {name}? They cannot sign in until re-enabled.'**
  String adminUsersDisableDescription(String name);

  /// No description provided for @adminUsersDisabling.
  ///
  /// In en, this message translates to:
  /// **'Disabling…'**
  String get adminUsersDisabling;

  /// No description provided for @adminUsersMakeAdmin.
  ///
  /// In en, this message translates to:
  /// **'Make admin'**
  String get adminUsersMakeAdmin;

  /// No description provided for @adminUsersMakeAdminTitle.
  ///
  /// In en, this message translates to:
  /// **'Make admin'**
  String get adminUsersMakeAdminTitle;

  /// No description provided for @adminUsersMakeAdminDescription.
  ///
  /// In en, this message translates to:
  /// **'Make {name} an administrator?'**
  String adminUsersMakeAdminDescription(String name);

  /// No description provided for @adminUsersMakeMember.
  ///
  /// In en, this message translates to:
  /// **'Make member'**
  String get adminUsersMakeMember;

  /// No description provided for @adminUsersMakeMemberTitle.
  ///
  /// In en, this message translates to:
  /// **'Make member'**
  String get adminUsersMakeMemberTitle;

  /// No description provided for @adminUsersMakeMemberDescription.
  ///
  /// In en, this message translates to:
  /// **'Make {name} a member?'**
  String adminUsersMakeMemberDescription(String name);

  /// No description provided for @adminUsersDeleteUser.
  ///
  /// In en, this message translates to:
  /// **'Delete user'**
  String get adminUsersDeleteUser;

  /// No description provided for @adminUsersDeleteUserTitle.
  ///
  /// In en, this message translates to:
  /// **'Delete user'**
  String get adminUsersDeleteUserTitle;

  /// No description provided for @adminUsersDeleteUserDescription.
  ///
  /// In en, this message translates to:
  /// **'Delete {name}? This cannot be undone.'**
  String adminUsersDeleteUserDescription(String name);

  /// No description provided for @adminUsersSoleTeamOwnerGuidance.
  ///
  /// In en, this message translates to:
  /// **'Disable the user, settle these teams in Teams without an active owner on this page, then delete the user.'**
  String get adminUsersSoleTeamOwnerGuidance;

  /// No description provided for @adminAuditTitle.
  ///
  /// In en, this message translates to:
  /// **'Audit'**
  String get adminAuditTitle;

  /// No description provided for @adminAuditDescription.
  ///
  /// In en, this message translates to:
  /// **'Recent activity across this deployment, newest first.'**
  String get adminAuditDescription;

  /// No description provided for @adminAuditKindLabel.
  ///
  /// In en, this message translates to:
  /// **'Kind'**
  String get adminAuditKindLabel;

  /// No description provided for @adminAuditKindAll.
  ///
  /// In en, this message translates to:
  /// **'All kinds'**
  String get adminAuditKindAll;

  /// No description provided for @adminAuditRangeLabel.
  ///
  /// In en, this message translates to:
  /// **'Time range'**
  String get adminAuditRangeLabel;

  /// No description provided for @adminAuditRangeAll.
  ///
  /// In en, this message translates to:
  /// **'All'**
  String get adminAuditRangeAll;

  /// No description provided for @adminAuditRange1h.
  ///
  /// In en, this message translates to:
  /// **'1h'**
  String get adminAuditRange1h;

  /// No description provided for @adminAuditRange24h.
  ///
  /// In en, this message translates to:
  /// **'24h'**
  String get adminAuditRange24h;

  /// No description provided for @adminAuditRange7d.
  ///
  /// In en, this message translates to:
  /// **'7d'**
  String get adminAuditRange7d;

  /// No description provided for @adminAuditRange30d.
  ///
  /// In en, this message translates to:
  /// **'30d'**
  String get adminAuditRange30d;

  /// No description provided for @adminAuditRangeCustom.
  ///
  /// In en, this message translates to:
  /// **'Custom'**
  String get adminAuditRangeCustom;

  /// No description provided for @adminAuditFromLabel.
  ///
  /// In en, this message translates to:
  /// **'From'**
  String get adminAuditFromLabel;

  /// No description provided for @adminAuditToLabel.
  ///
  /// In en, this message translates to:
  /// **'To'**
  String get adminAuditToLabel;

  /// No description provided for @adminAuditRangeError.
  ///
  /// In en, this message translates to:
  /// **'The start time must be before the end time.'**
  String get adminAuditRangeError;

  /// No description provided for @adminAuditUserLabel.
  ///
  /// In en, this message translates to:
  /// **'User ID'**
  String get adminAuditUserLabel;

  /// No description provided for @adminAuditUserPlaceholder.
  ///
  /// In en, this message translates to:
  /// **'UUID'**
  String get adminAuditUserPlaceholder;

  /// No description provided for @adminAuditUserError.
  ///
  /// In en, this message translates to:
  /// **'Enter a valid UUID.'**
  String get adminAuditUserError;

  /// No description provided for @adminAuditApplyFilters.
  ///
  /// In en, this message translates to:
  /// **'Apply filters'**
  String get adminAuditApplyFilters;

  /// No description provided for @adminAuditClearFilters.
  ///
  /// In en, this message translates to:
  /// **'Clear filters'**
  String get adminAuditClearFilters;

  /// No description provided for @adminAuditRefresh.
  ///
  /// In en, this message translates to:
  /// **'Refresh'**
  String get adminAuditRefresh;

  /// No description provided for @adminAuditLoading.
  ///
  /// In en, this message translates to:
  /// **'Loading audit events…'**
  String get adminAuditLoading;

  /// No description provided for @adminAuditEmpty.
  ///
  /// In en, this message translates to:
  /// **'No audit events match these filters.'**
  String get adminAuditEmpty;

  /// No description provided for @adminAuditTimelineLabel.
  ///
  /// In en, this message translates to:
  /// **'Audit events'**
  String get adminAuditTimelineLabel;

  /// No description provided for @adminAuditIdActor.
  ///
  /// In en, this message translates to:
  /// **'Actor'**
  String get adminAuditIdActor;

  /// No description provided for @adminAuditIdUser.
  ///
  /// In en, this message translates to:
  /// **'User'**
  String get adminAuditIdUser;

  /// No description provided for @adminAuditIdTeam.
  ///
  /// In en, this message translates to:
  /// **'Team'**
  String get adminAuditIdTeam;

  /// No description provided for @adminAuditIdItem.
  ///
  /// In en, this message translates to:
  /// **'Item'**
  String get adminAuditIdItem;

  /// No description provided for @adminAuditDetailsChange.
  ///
  /// In en, this message translates to:
  /// **'{from} → {to}'**
  String adminAuditDetailsChange(String from, String to);

  /// No description provided for @adminAuditDetailsStatus.
  ///
  /// In en, this message translates to:
  /// **'status: {status}'**
  String adminAuditDetailsStatus(String status);

  /// No description provided for @profileTitle.
  ///
  /// In en, this message translates to:
  /// **'Profile'**
  String get profileTitle;

  /// No description provided for @profileIdentityTitle.
  ///
  /// In en, this message translates to:
  /// **'Identity'**
  String get profileIdentityTitle;

  /// No description provided for @profileName.
  ///
  /// In en, this message translates to:
  /// **'Name'**
  String get profileName;

  /// No description provided for @profileEmail.
  ///
  /// In en, this message translates to:
  /// **'Email'**
  String get profileEmail;

  /// No description provided for @profileEmailVerified.
  ///
  /// In en, this message translates to:
  /// **'Verified'**
  String get profileEmailVerified;

  /// No description provided for @profileEmailUnverified.
  ///
  /// In en, this message translates to:
  /// **'Not verified'**
  String get profileEmailUnverified;

  /// No description provided for @profileManageAccount.
  ///
  /// In en, this message translates to:
  /// **'Manage account at identity provider'**
  String get profileManageAccount;

  /// No description provided for @profileApiKeyBody.
  ///
  /// In en, this message translates to:
  /// **'This deployment uses one local key. There is no separate account to manage here.'**
  String get profileApiKeyBody;

  /// No description provided for @profileAccountTitle.
  ///
  /// In en, this message translates to:
  /// **'Account'**
  String get profileAccountTitle;

  /// No description provided for @profileRole.
  ///
  /// In en, this message translates to:
  /// **'Role'**
  String get profileRole;

  /// No description provided for @profileStatus.
  ///
  /// In en, this message translates to:
  /// **'Status'**
  String get profileStatus;

  /// No description provided for @profileMemberSince.
  ///
  /// In en, this message translates to:
  /// **'Member since'**
  String get profileMemberSince;

  /// No description provided for @profileTeams.
  ///
  /// In en, this message translates to:
  /// **'Teams'**
  String get profileTeams;

  /// No description provided for @profileTeamsEmpty.
  ///
  /// In en, this message translates to:
  /// **'You have not joined a team yet.'**
  String get profileTeamsEmpty;

  /// No description provided for @profileDangerTitle.
  ///
  /// In en, this message translates to:
  /// **'Danger zone'**
  String get profileDangerTitle;

  /// No description provided for @profileDeleteBody.
  ///
  /// In en, this message translates to:
  /// **'Deleting your account removes you from axon. This cannot be undone.'**
  String get profileDeleteBody;

  /// No description provided for @profileDeleteAccount.
  ///
  /// In en, this message translates to:
  /// **'Delete my axon account'**
  String get profileDeleteAccount;

  /// No description provided for @profileDeleteTitle.
  ///
  /// In en, this message translates to:
  /// **'Delete my axon account'**
  String get profileDeleteTitle;

  /// No description provided for @profileDeleteDescription.
  ///
  /// In en, this message translates to:
  /// **'This removes your account and your memberships. Type your display name to confirm.'**
  String get profileDeleteDescription;

  /// No description provided for @profileDeleteInputLabel.
  ///
  /// In en, this message translates to:
  /// **'Display name'**
  String get profileDeleteInputLabel;

  /// No description provided for @profileDeleting.
  ///
  /// In en, this message translates to:
  /// **'Deleting…'**
  String get profileDeleting;

  /// No description provided for @profileSoleTeamOwnerGuidance.
  ///
  /// In en, this message translates to:
  /// **'Add another active owner to each team or delete the team first, then delete your account.'**
  String get profileSoleTeamOwnerGuidance;

  /// No description provided for @notFoundTitle.
  ///
  /// In en, this message translates to:
  /// **'Page not found'**
  String get notFoundTitle;

  /// No description provided for @notFoundBody.
  ///
  /// In en, this message translates to:
  /// **'The page you asked for does not exist.'**
  String get notFoundBody;

  /// No description provided for @pendingTitle.
  ///
  /// In en, this message translates to:
  /// **'Waiting for approval'**
  String get pendingTitle;

  /// No description provided for @pendingBody.
  ///
  /// In en, this message translates to:
  /// **'An administrator needs to approve your account before you can use axon.'**
  String get pendingBody;

  /// No description provided for @pendingTeamsTitle.
  ///
  /// In en, this message translates to:
  /// **'Teams you have joined'**
  String get pendingTeamsTitle;

  /// No description provided for @pendingTeamsEmpty.
  ///
  /// In en, this message translates to:
  /// **'You have not joined a team yet.'**
  String get pendingTeamsEmpty;

  /// No description provided for @pendingCheckStatus.
  ///
  /// In en, this message translates to:
  /// **'Check status'**
  String get pendingCheckStatus;

  /// No description provided for @pendingCheckingStatus.
  ///
  /// In en, this message translates to:
  /// **'Checking status…'**
  String get pendingCheckingStatus;

  /// No description provided for @pendingStillPending.
  ///
  /// In en, this message translates to:
  /// **'Your account is still waiting for approval.'**
  String get pendingStillPending;

  /// No description provided for @pendingHaveInvite.
  ///
  /// In en, this message translates to:
  /// **'I have an invite'**
  String get pendingHaveInvite;

  /// No description provided for @pendingJoined.
  ///
  /// In en, this message translates to:
  /// **'You joined {team}.'**
  String pendingJoined(String team);

  /// No description provided for @disabledTitle.
  ///
  /// In en, this message translates to:
  /// **'Account disabled'**
  String get disabledTitle;

  /// No description provided for @disabledBody.
  ///
  /// In en, this message translates to:
  /// **'Your account has been disabled. Ask an administrator to re-enable it.'**
  String get disabledBody;

  /// No description provided for @bootstrapLoading.
  ///
  /// In en, this message translates to:
  /// **'Starting axon…'**
  String get bootstrapLoading;

  /// No description provided for @bootstrapErrorTitle.
  ///
  /// In en, this message translates to:
  /// **'axon could not start'**
  String get bootstrapErrorTitle;

  /// No description provided for @bootstrapErrorBody.
  ///
  /// In en, this message translates to:
  /// **'The client could not load its configuration.'**
  String get bootstrapErrorBody;

  /// No description provided for @themeLabel.
  ///
  /// In en, this message translates to:
  /// **'Theme'**
  String get themeLabel;

  /// No description provided for @themeSystem.
  ///
  /// In en, this message translates to:
  /// **'System'**
  String get themeSystem;

  /// No description provided for @themeLight.
  ///
  /// In en, this message translates to:
  /// **'Light'**
  String get themeLight;

  /// No description provided for @themeDark.
  ///
  /// In en, this message translates to:
  /// **'Dark'**
  String get themeDark;

  /// No description provided for @statusActive.
  ///
  /// In en, this message translates to:
  /// **'active'**
  String get statusActive;

  /// No description provided for @statusPending.
  ///
  /// In en, this message translates to:
  /// **'pending'**
  String get statusPending;

  /// No description provided for @statusDisabled.
  ///
  /// In en, this message translates to:
  /// **'disabled'**
  String get statusDisabled;

  /// No description provided for @statusUnknown.
  ///
  /// In en, this message translates to:
  /// **'unknown'**
  String get statusUnknown;

  /// No description provided for @roleUnknown.
  ///
  /// In en, this message translates to:
  /// **'unknown'**
  String get roleUnknown;

  /// No description provided for @commonRetry.
  ///
  /// In en, this message translates to:
  /// **'Retry'**
  String get commonRetry;

  /// No description provided for @commonClose.
  ///
  /// In en, this message translates to:
  /// **'Close'**
  String get commonClose;

  /// No description provided for @commonCancel.
  ///
  /// In en, this message translates to:
  /// **'Cancel'**
  String get commonCancel;

  /// No description provided for @commonSave.
  ///
  /// In en, this message translates to:
  /// **'Save'**
  String get commonSave;

  /// No description provided for @commonSaving.
  ///
  /// In en, this message translates to:
  /// **'Saving…'**
  String get commonSaving;

  /// No description provided for @commonCopy.
  ///
  /// In en, this message translates to:
  /// **'Copy'**
  String get commonCopy;

  /// No description provided for @commonCopied.
  ///
  /// In en, this message translates to:
  /// **'Copied'**
  String get commonCopied;

  /// No description provided for @commonCopyFailed.
  ///
  /// In en, this message translates to:
  /// **'Copy failed'**
  String get commonCopyFailed;

  /// No description provided for @commonNever.
  ///
  /// In en, this message translates to:
  /// **'Never'**
  String get commonNever;

  /// No description provided for @commonPrevious.
  ///
  /// In en, this message translates to:
  /// **'Previous'**
  String get commonPrevious;

  /// No description provided for @commonNext.
  ///
  /// In en, this message translates to:
  /// **'Next'**
  String get commonNext;

  /// No description provided for @commonShowingRange.
  ///
  /// In en, this message translates to:
  /// **'{start}–{end} of {total}'**
  String commonShowingRange(String start, String end, String total);

  /// No description provided for @commonLoading.
  ///
  /// In en, this message translates to:
  /// **'Loading…'**
  String get commonLoading;

  /// No description provided for @authInviteDropped.
  ///
  /// In en, this message translates to:
  /// **'The invite was not kept when the server changed. Open the invite link again.'**
  String get authInviteDropped;

  /// No description provided for @authServerUrl.
  ///
  /// In en, this message translates to:
  /// **'Server'**
  String get authServerUrl;

  /// No description provided for @authChangeServer.
  ///
  /// In en, this message translates to:
  /// **'Change'**
  String get authChangeServer;

  /// No description provided for @authServerDialogTitle.
  ///
  /// In en, this message translates to:
  /// **'Change server'**
  String get authServerDialogTitle;

  /// No description provided for @authServerDialogDescription.
  ///
  /// In en, this message translates to:
  /// **'Enter the URL of the axon server to use.'**
  String get authServerDialogDescription;

  /// No description provided for @authServerPlaceholder.
  ///
  /// In en, this message translates to:
  /// **'https://axon.example'**
  String get authServerPlaceholder;

  /// No description provided for @authServerInvalid.
  ///
  /// In en, this message translates to:
  /// **'Enter a valid https URL (http is allowed only for a loopback host).'**
  String get authServerInvalid;

  /// No description provided for @authServerUnreachable.
  ///
  /// In en, this message translates to:
  /// **'axon could not be reached at that address.'**
  String get authServerUnreachable;

  /// No description provided for @authUnsupportedMode.
  ///
  /// In en, this message translates to:
  /// **'This server uses a sign-in method that this version of the app does not support. Update the app, or change the server.'**
  String get authUnsupportedMode;

  /// No description provided for @authChangeServerUrl.
  ///
  /// In en, this message translates to:
  /// **'Change server URL'**
  String get authChangeServerUrl;
}

class _AppLocalizationsDelegate
    extends LocalizationsDelegate<AppLocalizations> {
  const _AppLocalizationsDelegate();

  @override
  Future<AppLocalizations> load(Locale locale) {
    return SynchronousFuture<AppLocalizations>(lookupAppLocalizations(locale));
  }

  @override
  bool isSupported(Locale locale) =>
      <String>['en'].contains(locale.languageCode);

  @override
  bool shouldReload(_AppLocalizationsDelegate old) => false;
}

AppLocalizations lookupAppLocalizations(Locale locale) {
  // Lookup logic when only language code is specified.
  switch (locale.languageCode) {
    case 'en':
      return AppLocalizationsEn();
  }

  throw FlutterError(
    'AppLocalizations.delegate failed to load unsupported locale "$locale". This is likely '
    'an issue with the localizations generation tool. Please file an issue '
    'on GitHub with a reproducible sample app and the gen-l10n configuration '
    'that was used.',
  );
}
