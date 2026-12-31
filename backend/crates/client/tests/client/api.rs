//! The typed API: one method per `/api/v1` operation, against the real router over a loopback
//! socket.

use axon_api::testkit::{AuthMode, TestOptions};
use axon_client::{ClientError, ClientKind, MemoryStore, Session};
use axon_core::TeamId;
use axon_core::wire::{
    AuditKind, AuditQuery, CreateInviteRequest, CreateTeamRequest, CreateTokenRequest,
    DeleteMeRequest, DeleteTeamRequest, ErrorCode, InviteCodeRequest, MakeTeamOwnerRequest,
    OwnerlessTeamQuery, RenameTeamRequest, SetMemberRoleRequest, TeamRole, UserListQuery,
    UserPatch, UserRole, UserStatus,
};
use axon_http::StatusCode;
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::support::{api_key_session, serve, signed_in, until};

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn every_operation_round_trips(pool: PgPool) {
    let started = OffsetDateTime::now_utc();
    let served = serve(
        pool,
        TestOptions {
            bootstrap_email: Some("admin@example.com".to_owned()),
            ..TestOptions::default()
        },
    )
    .await;

    // me
    let admin = signed_in(&served, "admin", Some("admin@example.com")).await;
    let admin_me = admin.me().await.unwrap();
    assert_eq!(admin_me.user.display_name, "admin");
    assert_eq!(admin_me.user.email.as_deref(), Some("admin@example.com"));
    assert_eq!(admin_me.user.role, UserRole::Admin);
    assert_eq!(admin_me.user.status, UserStatus::Active);
    let admin_id = admin_me.user.id;

    // create_token, tokens
    let created_token = admin
        .create_token(&CreateTokenRequest {
            team_id: None,
            name: "laptop".to_owned(),
            expires_at: None,
        })
        .await
        .unwrap();
    assert_eq!(created_token.token.name, "laptop");
    let tokens = admin.tokens().await.unwrap();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].id, created_token.token.id);
    assert_eq!(tokens[0].name, "laptop");

    // create_team, rename_team, teams
    let created_team = admin
        .create_team(&CreateTeamRequest {
            name: "team".to_owned(),
        })
        .await
        .unwrap();
    assert_eq!(created_team.name, "team");
    let renamed_name = "renamed".to_owned();
    let renamed = admin
        .rename_team(
            created_team.id,
            &RenameTeamRequest {
                name: renamed_name.clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.id, created_team.id);
    assert_eq!(renamed.name, renamed_name);
    let team_id = created_team.id;
    let teams = admin.teams().await.unwrap();
    assert_eq!(teams.len(), 1);
    assert_eq!(teams[0].team.id, team_id);
    assert_eq!(teams[0].role, TeamRole::Owner);

    // create_invite, invites (invite A)
    let invite_a = admin
        .create_invite(team_id, &CreateInviteRequest { email: None })
        .await
        .unwrap();
    assert_eq!(invite_a.invite.team_id, team_id);
    let listed = admin.invites(team_id).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, invite_a.invite.id);

    // bob signs in pending; inspect_invite, redeem_invite
    let bob = signed_in(&served, "bob", Some("bob@example.com")).await;
    let bob_pending = bob.me().await.unwrap();
    assert_eq!(bob_pending.user.status, UserStatus::Pending);
    let bob_id = bob_pending.user.id;
    let code = InviteCodeRequest {
        code: invite_a.code.clone(),
    };
    let preview = bob.inspect_invite(&code).await.unwrap();
    assert_eq!(preview.team_id, team_id);
    assert_eq!(preview.team_name, renamed_name);
    let joined = bob.redeem_invite(&code).await.unwrap();
    assert_eq!(joined.team.id, team_id);
    assert_eq!(joined.role, TeamRole::Member);

    // users, update_user
    let pending = admin
        .users(&UserListQuery {
            search: Some("bob".to_owned()),
            status: Some(UserStatus::Pending),
            page: None,
            page_size: None,
        })
        .await
        .unwrap();
    assert_eq!(pending.total, 1);
    assert_eq!(pending.items.len(), 1);
    assert_eq!(pending.items[0].id, bob_id);
    assert_eq!(pending.items[0].display_name, "bob");
    let approved = admin
        .update_user(
            bob_id,
            &UserPatch {
                role: None,
                status: Some(UserStatus::Active),
            },
        )
        .await
        .unwrap();
    assert_eq!(approved.id, bob_id);
    assert_eq!(approved.status, UserStatus::Active);

    // user
    let bob_detail = admin.user(bob_id).await.unwrap();
    assert_eq!(bob_detail.user.id, bob_id);
    assert_eq!(bob_detail.user.status, UserStatus::Active);
    assert!(
        bob_detail
            .teams
            .iter()
            .any(|membership| membership.team.id == team_id && membership.role == TeamRole::Member)
    );

    // team
    let detail = admin.team(team_id).await.unwrap();
    assert_eq!(detail.team.id, team_id);
    assert_eq!(detail.role, TeamRole::Owner);
    assert_eq!(detail.members.len(), 2);
    assert!(
        detail
            .members
            .iter()
            .any(|member| member.user_id == bob_id && member.role == TeamRole::Member)
    );

    // audit
    let audit = admin
        .audit(&AuditQuery {
            kind: Some(AuditKind::TeamMemberJoined),
            from: Some(started),
            to: None,
            user: None,
            page: None,
            page_size: None,
        })
        .await
        .unwrap();
    assert_eq!(audit.total, 1, "the join is in the audit log: {audit:?}");
    assert!(
        audit
            .items
            .iter()
            .any(|event| event.kind == AuditKind::TeamMemberJoined
                && event.subject_user_id == Some(bob_id)),
        "{audit:?}"
    );

    // set_member_role, remove_member
    admin
        .set_member_role(
            team_id,
            bob_id,
            &SetMemberRoleRequest {
                role: TeamRole::Owner,
            },
        )
        .await
        .unwrap();
    admin.remove_member(team_id, bob_id).await.unwrap();
    let detail = admin.team(team_id).await.unwrap();
    assert_eq!(detail.members.len(), 1);
    assert_eq!(detail.members[0].user_id, admin_id);
    assert_eq!(detail.members[0].role, TeamRole::Owner);

    // create_invite (invite B), revoke_invite, invites
    let invite_b = admin
        .create_invite(team_id, &CreateInviteRequest { email: None })
        .await
        .unwrap();
    admin
        .revoke_invite(team_id, invite_b.invite.id)
        .await
        .unwrap();
    let listed = admin.invites(team_id).await.unwrap();
    assert!(
        listed.iter().all(|invite| invite.id != invite_b.invite.id),
        "{listed:?}"
    );

    // revoke_token, tokens, delete_team
    admin.revoke_token(created_token.token.id).await.unwrap();
    assert_eq!(admin.tokens().await.unwrap(), Vec::new());
    admin
        .delete_team(
            team_id,
            &DeleteTeamRequest {
                confirm_name: renamed_name,
            },
        )
        .await
        .unwrap();

    // delete_user
    admin.delete_user(bob_id).await.unwrap();

    // carol signs in pending; update_user; delete_me through until
    let carol = signed_in(&served, "carol", Some("carol@example.com")).await;
    let carol_pending = carol.me().await.unwrap();
    assert_eq!(carol_pending.user.status, UserStatus::Pending);
    let carol_id = carol_pending.user.id;
    let approved = admin
        .update_user(
            carol_id,
            &UserPatch {
                role: None,
                status: Some(UserStatus::Active),
            },
        )
        .await
        .unwrap();
    assert_eq!(approved.status, UserStatus::Active);
    let delete_carol = DeleteMeRequest {
        confirm_display_name: "carol".to_owned(),
    };
    let deleted = until(
        || carol.delete_me(&delete_carol),
        |result| match result {
            Err(ClientError::Api(api)) => {
                api.status != StatusCode::FORBIDDEN || api.problem.code != ErrorCode::AccountPending
            }
            _ => true,
        },
    )
    .await;
    deleted.unwrap();
    let after = carol.me().await.unwrap_err();
    assert!(matches!(after, ClientError::NotSignedIn), "{after:?}");
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn problems_come_back_typed(pool: PgPool) {
    let served = serve(
        pool,
        TestOptions {
            mode: AuthMode::ApiKey,
            ..TestOptions::default()
        },
    )
    .await;
    let session = api_key_session(&served).await;

    // team: a missing team is 404 NotFound
    let missing: TeamId = "0190e8a0-0000-7000-8000-00000000dead".parse().unwrap();
    let error = session.team(missing).await.unwrap_err();
    let ClientError::Api(api) = &error else {
        panic!("expected an API error, got {error:?}");
    };
    assert_eq!(api.status, StatusCode::NOT_FOUND);
    assert_eq!(api.problem.code, ErrorCode::NotFound);

    // delete_me: not available in api_key mode
    let error = session
        .delete_me(&DeleteMeRequest {
            confirm_display_name: "local".to_owned(),
        })
        .await
        .unwrap_err();
    let ClientError::Api(api) = &error else {
        panic!("expected an API error, got {error:?}");
    };
    assert_eq!(api.status, StatusCode::FORBIDDEN);
    assert_eq!(api.problem.code, ErrorCode::Forbidden);

    // create_token: an empty name is 422 ValidationFailed
    let error = session
        .create_token(&CreateTokenRequest {
            team_id: None,
            name: String::new(),
            expires_at: None,
        })
        .await
        .unwrap_err();
    let ClientError::Api(api) = &error else {
        panic!("expected an API error, got {error:?}");
    };
    assert_eq!(api.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(api.problem.code, ErrorCode::ValidationFailed);

    // users: an unknown status cannot be encoded, and nothing is sent
    let query = UserListQuery {
        search: None,
        status: Some(UserStatus::Unknown),
        page: None,
        page_size: None,
    };
    let error = session.users(&query).await.unwrap_err();
    assert!(matches!(error, ClientError::Encode), "{error:?}");

    // A session with no credential reports Encode rather than NotSignedIn, which proves the call
    // fails before the session is loaded or a request is sent.
    let unsigned = Session::new(
        served.client.clone(),
        MemoryStore::default(),
        ClientKind::Cli,
    );
    let error = unsigned.users(&query).await.unwrap_err();
    assert!(matches!(error, ClientError::Encode), "{error:?}");
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn audit_query_times_reach_the_server(pool: PgPool) {
    let served = serve(
        pool,
        TestOptions {
            mode: AuthMode::ApiKey,
            ..TestOptions::default()
        },
    )
    .await;
    let session = api_key_session(&served).await;
    let after_everything = OffsetDateTime::now_utc() + time::Duration::hours(1);

    let page = session
        .audit(&AuditQuery {
            kind: None,
            from: Some(after_everything),
            to: None,
            user: None,
            page: None,
            page_size: None,
        })
        .await
        .unwrap();

    assert_eq!(page.total, 0);
    assert_eq!(page.items, Vec::new());
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn secrets_on_the_wire_stay_redacted(pool: PgPool) {
    let served = serve(
        pool,
        TestOptions {
            mode: AuthMode::ApiKey,
            ..TestOptions::default()
        },
    )
    .await;
    let session = api_key_session(&served).await;

    let created_token = session
        .create_token(&CreateTokenRequest {
            team_id: None,
            name: "laptop".to_owned(),
            expires_at: None,
        })
        .await
        .unwrap();
    let token_secret = created_token.secret.expose().to_owned();
    assert_ne!(token_secret, "");
    let debug = format!("{created_token:?}");
    assert!(debug.contains("CreatedToken"), "{debug}");
    assert!(!debug.contains(&token_secret), "{debug}");

    let team = session
        .create_team(&CreateTeamRequest {
            name: "team".to_owned(),
        })
        .await
        .unwrap();
    let created_invite = session
        .create_invite(team.id, &CreateInviteRequest { email: None })
        .await
        .unwrap();
    let invite_code = created_invite.code.expose().to_owned();
    assert_ne!(invite_code, "");
    let debug = format!("{created_invite:?}");
    assert!(debug.contains("CreatedInvite"), "{debug}");
    assert!(!debug.contains(&invite_code), "{debug}");
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn an_admin_settles_ownerless_teams(pool: PgPool) {
    let served = serve(
        pool,
        TestOptions {
            bootstrap_email: Some("admin@example.com".to_owned()),
            ..TestOptions::default()
        },
    )
    .await;
    let admin = signed_in(&served, "admin", Some("admin@example.com")).await;
    let admin_id = admin.me().await.unwrap().user.id;
    let bob = signed_in(&served, "bob", Some("bob@example.com")).await;
    let bob_id = bob.me().await.unwrap().user.id;
    admin
        .update_user(
            bob_id,
            &UserPatch {
                role: None,
                status: Some(UserStatus::Active),
            },
        )
        .await
        .unwrap();

    let create_one = CreateTeamRequest {
        name: "one".to_owned(),
    };
    let one = until(
        || bob.create_team(&create_one),
        |result| match result {
            Err(ClientError::Api(api)) => api.problem.code != ErrorCode::AccountPending,
            _ => true,
        },
    )
    .await
    .unwrap();
    let two = bob
        .create_team(&CreateTeamRequest {
            name: "two".to_owned(),
        })
        .await
        .unwrap();
    let invite = bob
        .create_invite(one.id, &CreateInviteRequest { email: None })
        .await
        .unwrap();
    admin
        .redeem_invite(&InviteCodeRequest {
            code: invite.code.clone(),
        })
        .await
        .unwrap();
    admin
        .update_user(
            bob_id,
            &UserPatch {
                role: None,
                status: Some(UserStatus::Disabled),
            },
        )
        .await
        .unwrap();

    let listed = admin
        .ownerless_teams(&OwnerlessTeamQuery {
            page: None,
            page_size: Some(1),
        })
        .await
        .unwrap();
    assert_eq!(listed.total, 2);
    assert_eq!(listed.page, 1);
    assert_eq!(listed.page_size, 1);
    assert_eq!(listed.items.len(), 1);
    assert_eq!(listed.items[0].team.name, "one");
    assert!(listed.items[0].can_delete);

    let error = admin
        .make_team_owner(one.id, &MakeTeamOwnerRequest { user_id: bob_id })
        .await
        .unwrap_err();
    let ClientError::Api(api) = &error else {
        panic!("expected an API error, got {error:?}");
    };
    assert_eq!(api.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(api.problem.code, ErrorCode::ValidationFailed);
    admin.remove_team_owner(one.id, bob_id).await.unwrap();
    admin
        .make_team_owner(one.id, &MakeTeamOwnerRequest { user_id: admin_id })
        .await
        .unwrap();
    let error = admin.remove_team_owner(one.id, bob_id).await.unwrap_err();
    let ClientError::Api(api) = &error else {
        panic!("expected an API error, got {error:?}");
    };
    assert_eq!(api.status, StatusCode::CONFLICT);
    assert_eq!(api.problem.code, ErrorCode::Conflict);

    let error = admin
        .delete_ownerless_team(
            one.id,
            &DeleteTeamRequest {
                confirm_name: "one".to_owned(),
            },
        )
        .await
        .unwrap_err();
    let ClientError::Api(api) = &error else {
        panic!("expected an API error, got {error:?}");
    };
    assert_eq!(api.status, StatusCode::CONFLICT);
    assert_eq!(api.problem.code, ErrorCode::Conflict);
    admin
        .delete_ownerless_team(
            two.id,
            &DeleteTeamRequest {
                confirm_name: "two".to_owned(),
            },
        )
        .await
        .unwrap();

    let listed = admin
        .ownerless_teams(&OwnerlessTeamQuery {
            page: None,
            page_size: None,
        })
        .await
        .unwrap();
    assert_eq!(listed.total, 0);
}

#[sqlx::test(migrator = "axon_api::testkit::MIGRATOR")]
async fn team_tokens_round_trip(pool: PgPool) {
    let served = serve(
        pool,
        TestOptions {
            bootstrap_email: Some("admin@example.com".to_owned()),
            ..TestOptions::default()
        },
    )
    .await;
    let admin = signed_in(&served, "admin", Some("admin@example.com")).await;
    let team = admin
        .create_team(&CreateTeamRequest {
            name: "Platform".to_owned(),
        })
        .await
        .unwrap();

    let created = admin
        .create_token(&CreateTokenRequest {
            team_id: Some(team.id),
            name: "ci".to_owned(),
            expires_at: None,
        })
        .await
        .unwrap();

    assert_eq!(created.token.team_id, Some(team.id));
    assert_eq!(created.token.team_name.as_deref(), Some("Platform"));
    let tokens = admin.tokens().await.unwrap();
    let listed = tokens
        .iter()
        .find(|token| token.id == created.token.id)
        .unwrap();
    assert_eq!(listed.team_id, Some(team.id));
    assert_eq!(listed.team_name.as_deref(), Some("Platform"));
}
