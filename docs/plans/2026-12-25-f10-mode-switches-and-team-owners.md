# F10: Mode Switches and Team Owners Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In `oidc` mode, stop counting the local `api_key` user as a team owner, so that an admin can settle a team it shares with OIDC users, without giving the admin a way to destroy what the local user owns. Let an admin undo a promotion.

**Architecture:** The owner queries in `axon-data` take `include_local`, as `users::count_active_admins` already does, and `axon-auth` passes it from the auth mode. A new query, `is_ownerless`, holds the same condition as the ownerless list, so `make_owner` accepts exactly the teams the list shows, and `delete_ownerless` those of them that the local user does not own. A team whose last active OIDC member goes returns to the local user, which keeps every account deletable. `remove_owner` is the mirror of `make_owner`, behind the same `lock_ownerless`.

**Tech Stack:** Rust, sqlx on PostgreSQL 18, axum, utoipa. No new dependency, no schema change. One new route, `DELETE /api/v1/admin/teams/{id}/owners/{user_id}`, and one new wire field, `OwnerlessTeam::can_delete`.

**Spec:** [Contract 02 F10](../contracts/02.%20Foundation.md#f10-mode-switches-and-team-owners), with "Mode switches and team owners" and "Demoting an owner as an admin" under Teams in its [`axon-auth`](../contracts/02.%20Foundation.md#axon-auth) section and under [Testing](../contracts/02.%20Foundation.md#testing). [Contract 01 Teams](../contracts/01.%20Vision%20and%20architecture.md#teams) holds the rule.

## Carried-over work

Every `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-25. No entry has an F10 trigger. `i4-verification`, `f6-verification`, `f7-verification` and `i8-verification` still wait for the user, as the F9 plan says.

## Checked before planning

A throwaway test on `263cd7d` showed the gap: the local user creates a team and an invite in `api_key` mode, and an OIDC user redeems it in `oidc` mode. `list_ownerless` then returns 0 teams, and `make_owner` and `delete_ownerless` are `Conflict`. Once the OIDC user is an owner too, they can leave, and the team is stuck again.

## Decisions

Settled with the user on 2026-12-25, and in 01 and 02:

- **An admin never deletes a team the local user owns.** `delete_ownerless` answers 409 `conflict`. Only an OIDC owner of the team, who was invited into it, can destroy it, with the ordinary `Teams::delete`. An admin who is an active member can still make themselves an owner and then delete the team; both steps are in the audit log.
- **An admin may still make an active member an owner of such a team.** The local user stays an owner beside them. An OIDC owner keeps full rights, including removing the local user.
- **What "without an active owner" means.** No owner counts, and either the local user is not an owner (the F9 case) or at least one OIDC user is an active member. A team of the local user with no active OIDC member offers an admin no action, so it is not listed.
- **A team goes back to the local user.** When the local user is an owner and no other OIDC member is active, the last OIDC owner may leave, and may be deleted by an admin or through `delete_me`. Otherwise a disabled co-owner could never be deleted. Demotion stays refused, because the user would stay in a team nobody can manage.
- **The list says what an admin cannot delete.** `can_delete` is false when the local user owns the team. The list hides the local user, so a client could not tell otherwise.
- **Whoever may promote may demote, and whoever may add may remove.** Team owners already can. Admins could promote but not demote, so they get `remove_owner`. They cannot add a member, so they cannot remove one.
- **An admin demotes only in a team of the ownerless list, and never the local user.** Without the first limit an admin could demote the owners of any team and then delete it. Without the second they could do that to a team of the local user. An admin cannot promote the local user either.
- **An admin may demote the last owner.** The undo needs it when the wrongly promoted user is the only owner. Nobody could manage the team before either, because every OIDC owner of a listed team is disabled. The team stays listed, and the user can be deleted.
- **Nobody makes the local user an owner in `oidc` mode.** `set_member_role` answers `Validation`. Otherwise an OIDC owner could put a team out of an admin's reach for deletion and then leave. The local user therefore owns only what it created in `api_key` mode. An owner who demotes it cannot reverse that in `oidc` mode.
- **Only ownership protects a team.** One without an active owner where the local user is a plain member can be deleted, as F9 has it.

Following from these:

- **A `pending` or `disabled` OIDC member alone does not list a team of the local user.** It appears once an admin approves or enables them, also after it went back to the local user.
- **A demotion by an admin has the side effects of any other.** The open invites the user made for the team are revoked, and `team_role_changed` names the admin.

## Global Constraints

- US English everywhere. Conventional Commits, each ending with the `Co-Authored-By` line the session gives. Work and commit directly on local `stage`; create no work branch. Never merge to `main`; do not push without the user's word.
- Paths are relative to the repository root. `cargo` runs in `backend/`; `./db.sh` and `git` run at the root.
- No `unwrap`, `expect` or `panic!` outside tests. Public fallible functions carry an `# Errors` section.
- Lock order is unchanged: the admin lock, team rows, the user row, other rows.
- Database tests run through `./db.sh test …`, which sets `DATABASE_URL` from the vault. Never print that value.
- After a query changes, run `./db.sh prepare` before anything else compiles, and commit `backend/.sqlx/` with the change. `backend/openapi.json` is written by `cargo xtask openapi`. Neither is edited by hand.
- Tests run scoped to the crates and modules a task touches.

## Review Focus

- **An admin deletes a team the local user owns.** 409, whatever name is typed, and nothing changes. Test: `an_admin_cannot_delete_a_team_of_the_local_user`.
- **The last OIDC owner leaves, is demoted or is deleted while the local user is the other owner and another OIDC member is active.** Refused. Test: `the_local_user_does_not_keep_a_team`.
- **The same with no other active OIDC member.** Leaving and deletion succeed and the team stays with the local user; demotion is refused. Tests: `the_last_oidc_owner_leaves_the_team_to_the_local_user`, `an_account_shared_with_the_local_user_alone_can_be_deleted`.
- **An admin calls the actions on the local user's own team by id.** 409 for both, and nothing changes. Test: `a_team_of_the_local_user_alone_stays_with_it`.
- **The only OIDC member is still `pending`.** Not listed until approved. Test: `a_team_is_listed_once_its_member_is_approved`.
- **An OIDC owner promotes the local user.** 422, also after demoting it. Test: `nobody_makes_the_local_user_an_owner`.
- **An admin demotes an owner of a team that has an active owner, or the local user, or someone who is not an owner.** 409, 404 and 404, and nothing changes. Tests: `only_an_owner_of_an_ownerless_team_is_demoted`, `an_admin_does_not_demote_the_local_user`.
- **An admin demotes the only owner.** The team stays listed with no owner, and can be handed over or deleted. Test: `an_admin_demotes_the_last_owner`.
- **The same database in `api_key` mode.** The local user counts, so its teams are not ownerless and an OIDC co-owner can be demoted. Test: `the_local_user_does_not_keep_a_team`, last part.

---

### Task 1: The local user counts as an owner only in `api_key` mode

**Files:**
- Modify: `backend/crates/data/src/teams.rs`
- Modify: `backend/crates/auth/src/context.rs`, `backend/crates/auth/src/teams.rs`, `backend/crates/auth/src/users.rs`
- Regenerate: `backend/.sqlx/`
- Test: `backend/crates/data/tests/repos/teams.rs`, `backend/crates/auth/tests/services/ownerless.rs`

**Interfaces:**
- Produces, in `axon_data::teams`:

```rust
pub async fn has_active_owner(conn: &mut PgConnection, team: TeamId, besides: UserId, include_local: bool) -> Result<bool, DataError>
pub async fn is_ownerless(conn: &mut PgConnection, team: TeamId, include_local: bool) -> Result<bool, DataError>
pub async fn list_ownerless(conn: &mut PgConnection, page: Pagination, include_local: bool) -> Result<ResultSet<OwnerlessTeam>, DataError>
pub async fn sole_owned_by(conn: &mut PgConnection, user: UserId, include_local: bool) -> Result<Vec<TeamId>, DataError>
/// Whether the local user is an owner of `team`.
pub async fn owned_by_local_user(conn: &mut PgConnection, team: TeamId) -> Result<bool, DataError>
/// Whether `team` stays with the local user alone once `leaver` is gone: the local user is another
/// owner of it, and no other OIDC user is an active member.
pub async fn returns_to_local_user(conn: &mut PgConnection, team: TeamId, leaver: UserId) -> Result<bool, DataError>
```

- Adds `pub can_delete: bool` to `axon_data::teams::OwnerlessTeam`: false when the local user is an owner. Task 3 puts it on the wire.
- Produces, on `axon_auth::AuthContext`: `pub(crate) fn counts_local_user(&self) -> bool`, true in `api_key` mode only.

- [ ] **Step 1: Write the failing service tests** in `services/ownerless.rs`, on this scene:

```rust
/// A deployment that ran in `api_key` mode, where the local user created "Crew", with an invite,
/// and "Private", and that now runs in `oidc` mode with the admin `root`.
struct Switched {
    api_key: Started,
    oidc: Started,
    local_p: Principal,
    root_p: Principal,
    crew: TeamId,
    private: TeamId,
    code: SecretString,
}

impl Switched {
    async fn new(pool: &PgPool) -> Self {
        let api_key = start_api_key(pool).await;
        let local_p = api_key.call(LOCAL_KEY, RouteGroup::Api).await.unwrap();
        let teams = Teams::new(api_key.ctx.clone());
        let crew = teams.create(&local_p, "Crew").await.unwrap().id;
        let private = teams.create(&local_p, "Private").await.unwrap().id;
        let code = teams.create_invite(&local_p, crew, None).await.unwrap().code;
        let oidc = start_oidc(pool).await;
        let (_, root_p) = admin(pool, "root").await;
        Self { api_key, oidc, local_p, root_p, crew, private, code }
    }
}
```

| Test | Asserts, in `oidc` mode unless it says otherwise |
| --- | --- |
| `a_mode_switch_lists_the_shared_team` | The active user `heir` redeems the code. `list_ownerless` has `total` 1: "Crew" with the members `[shown(&heir, TeamRole::Member)]`. `make_owner(root, crew, heir)` is `Ok` and the list is empty. The local user is still an `Owner`; `heir` removes it with `remove_member`, which is `Ok`. |
| `an_admin_cannot_delete_a_team_of_the_local_user` | `heir` redeems the code. `delete_ownerless(root, crew, …)` is `Conflict` with "Crew" and with "wrong", the number of audit rows does not change, and the team still exists. `make_owner(root, crew, heir)` is `Ok`; `Teams::delete(heir, crew, "Crew")` is `Ok` and the team is gone. "Private" still exists. |
| `a_team_of_the_local_user_alone_stays_with_it` | Nobody redeems the code. The list has `total` 0. On "Private", `make_owner` for `root` and `delete_ownerless` with the right name are both `Conflict`. The number of audit rows does not change. |
| `a_team_is_listed_once_its_member_is_approved` | A `pending` user redeems the code: `total` is 0 and `make_owner(root, crew, pending)` is `Conflict`. `root` sets them `Active` through `Users::update`: `total` is 1. |
| `the_local_user_does_not_keep_a_team` | `heir` joins "Crew" as `Owner` and `mate` as an active `Member`, both through `join`. `heir` leaving and `heir` demoting themselves are `LastTeamOwner`; `Users::delete(root, heir)` and `Users::delete_me(heir, "heir")` are `SoleTeamOwner { teams: [crew] }`. Then, on `api_key.ctx`: `list_ownerless` for the local user has `total` 0, and the local user makes `heir` a `Member`, which is `Ok`. |
| `the_last_oidc_owner_leaves_the_team_to_the_local_user` | `heir` joins "Crew" as `Owner` and a `pending` user as `Member`. `heir` demoting themselves is `LastTeamOwner`; `heir` leaving is `Ok`. The list has `total` 0. On `api_key.ctx`, `Teams::get(local, crew)` has the role `Owner`. `root` approves the pending user: `total` is 1. |
| `an_account_shared_with_the_local_user_alone_can_be_deleted` | `heir` joins "Crew" and `mate` joins "Private", each as `Owner`, and `root` disables `heir` through `Users::update`. The list has `total` 0 and `delete_ownerless(root, crew, "Crew")` is `Conflict`. `Users::delete(root, heir)` and `Users::delete_me(mate, "mate")` are `Ok`. Both teams still exist with the local user as `Owner`. |
| `a_team_where_the_local_user_is_a_member_can_be_deleted` | On the F9 `Scene`, the local user (from `users::ensure_local_admin`) joins "Crew" as `Member`. `delete_ownerless(root, crew, "Crew")` is `Ok`. |
| `nobody_makes_the_local_user_an_owner` | `heir` joins "Crew" as `Owner`. `heir` makes the local user a `Member`, which is `Ok`, and then an `Owner`, which is `Validation`; its role stays `Member`. |

- [ ] **Step 2: Run them.** `./db.sh test -p axon-auth --test services -- ownerless`. Expected: the nine F9 tests pass. Three new tests pass too, because they pin what must not change: `a_team_of_the_local_user_alone_stays_with_it`, `an_account_shared_with_the_local_user_alone_can_be_deleted` and `a_team_where_the_local_user_is_a_member_can_be_deleted`. The other six new tests FAIL.

- [ ] **Step 3: Write the failing data test** in `repos/teams.rs`:

```rust
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn the_local_user_counts_only_when_included(pool: PgPool) {
    let local = support::local_admin(&pool).await;
    let ada = active(&pool, "ada").await;
    let shared = support::team(&pool, "Shared", local.id).await;
    let private = support::team(&pool, "Private", local.id).await;
    assert!(add(&pool, shared.id, ada.id, TeamRole::Member).await);

    // (team, include_local, ownerless)
    for (team, include_local, expected) in [
        (shared.id, false, true),
        (shared.id, true, false),
        (private.id, false, false),
        (private.id, true, false),
    ] {
        assert_eq!(is_ownerless(&pool, team, include_local).await, expected, "{team:?} {include_local}");
    }
    let listed = ownerless(&pool, 1, 50, false).await;
    assert_eq!((listed.total, names(&listed)), (1, vec!["Shared"]));
    assert_eq!(listed.data[0].members, [shown(&ada, TeamRole::Member)]);
    assert!(!listed.data[0].can_delete);
    assert_eq!(ownerless(&pool, 1, 50, true).await.total, 0);

    let both = support::team(&pool, "Both", ada.id).await;
    assert!(add(&pool, both.id, local.id, TeamRole::Owner).await);
    assert!(!active_owner(&pool, both.id, ada.id, false).await);
    assert!(active_owner(&pool, both.id, ada.id, true).await);

    // Ada is the only active OIDC member, so without her the team goes back to the local user.
    assert!(returns_to_local(&pool, both.id, ada.id).await);
    assert_eq!(sole(&pool, ada.id, false).await, []);
    let bob = active(&pool, "bob").await;
    assert!(add(&pool, both.id, bob.id, TeamRole::Member).await);
    assert!(!returns_to_local(&pool, both.id, ada.id).await);
    assert_eq!(sole(&pool, ada.id, false).await, [both.id]);
    assert_eq!(sole(&pool, ada.id, true).await, []);

    // The local user never leaves a team to itself.
    assert!(!returns_to_local(&pool, private.id, local.id).await);
    assert!(owned_by_local(&pool, both.id).await);
    let own = support::team(&pool, "Own", ada.id).await;
    assert!(add(&pool, own.id, local.id, TeamRole::Member).await);
    assert!(!owned_by_local(&pool, own.id).await);
    assert!(!returns_to_local(&pool, own.id, ada.id).await);
}
```

The helpers `active_owner`, `sole` and `ownerless` pass the new parameter on. `is_ownerless`, `returns_to_local` and `owned_by_local` are new ones like them. In the existing data tests:

- Calls pass `include_local: false`. No local user owns a team in them, so their results stay.
- `list_ownerless_shows_owners_and_active_members`, where the local user is a plain member of "Alpha", also asserts `can_delete` for both teams. In the service tests, `a_mode_switch_lists_the_shared_team` now asserts `!can_delete`, and `a_team_where_the_local_user_is_a_member_can_be_deleted` asserts `can_delete` before it deletes.
- In `a_disabled_owner_does_not_count`, the two assertions with `None` become `!is_ownerless` and `is_ownerless`.

- [ ] **Step 4: Change the queries** in `data/src/teams.rs`.

- `has_active_owner` and the `NOT EXISTS` of `sole_owned_by` add `AND ($n OR u.issuer <> $m)`, with `include_local` and `LOCAL_ISSUER`. `besides` is now required, because `is_ownerless` answers the question that passed `None`; its comparison becomes `m.user_id <> $2`.
- `is_ownerless` and the first two statements of `list_ownerless` share this condition on a team `t`:

```sql
NOT EXISTS (
    SELECT 1 FROM team_members m
    JOIN users u ON u.id = m.user_id
    WHERE m.team_id = t.id AND m.role = 'owner' AND u.status = 'active'
        AND ($n OR u.issuer <> $m)
) AND (
    NOT EXISTS (
        SELECT 1 FROM team_members m
        JOIN users u ON u.id = m.user_id
        WHERE m.team_id = t.id AND m.role = 'owner' AND u.issuer = $m
    ) OR EXISTS (
        SELECT 1 FROM team_members m
        JOIN users u ON u.id = m.user_id
        WHERE m.team_id = t.id AND u.status = 'active' AND u.issuer <> $m
    )
)
```

- `is_ownerless` selects from `teams t WHERE t.id = $1`, so it returns `false` for a team that does not exist. Without that row the condition would be true of a missing team.
- The page statement of `list_ownerless` also selects the first `NOT EXISTS` of the bracket as `"can_delete!"`. `Record` has no such column, so that statement uses `query!`.
- `returns_to_local_user` is true when both hold, with `besides` for `leaver`:

```sql
EXISTS (
    SELECT 1 FROM team_members m
    JOIN users u ON u.id = m.user_id
    WHERE m.team_id = $1 AND m.role = 'owner' AND u.issuer = $3 AND m.user_id <> $2
) AND NOT EXISTS (
    SELECT 1 FROM team_members m
    JOIN users u ON u.id = m.user_id
    WHERE m.team_id = $1 AND u.status = 'active' AND u.issuer <> $3 AND m.user_id <> $2
)
```

- `sole_owned_by` leaves out the teams for which the same is true, by adding `AND NOT (…)` with that condition on its own row. Say on both that they must change together. Neither needs the mode: in `api_key` mode the local user already counts as the other active owner.
- `returns_to_local_user` is read under the team lock, not the admin lock, when a member leaves. A member enabled or approved a moment later is then in a team without an active owner, which is listed again. Say so in its doc.
- The doc of `list_ownerless` says that a listed team's actions answer 409 when it now has an active owner. Add that they also do when the local user owns the team and its last active OIDC member is gone, and that a team with `can_delete` false always refuses the deletion.
- Document `include_local` in the words of `count_active_admins` ("which is for `api_key` mode"). Say on `is_ownerless` that its condition is that of `list_ownerless` and must change with it, and that the status is stable only under `users::lock_admins`.

- [ ] **Step 5: Pass the mode from `axon-auth`.**

- `AuthContext::counts_local_user` compares `settings.mode` with `AuthMode::ApiKey`. `Users::ensure_another_admin` uses it in place of its own comparison.
- `Teams::set_member_role`, `Teams::remove_member`, `Teams::list_ownerless` and `Users::delete_user` pass it on.
- `Teams::set_member_role` refuses an `Owner` target whose `issuer` is `LOCAL_ISSUER` when `!counts_local_user()`: `ServiceError::Validation("the local user cannot own a team in this mode")`. Its `# Errors` say so. `make_owner` needs no such check, because `users::get_visible` hides the local user.
- `lock_ownerless` answers `Conflict` when `!teams::is_ownerless(tx, team, …)`. Its comment, and the `# Errors` of `make_owner` and `delete_ownerless`, say that a team of the local user with no active OIDC member is a conflict too.
- `delete_ownerless` then answers `Conflict` when `teams::owned_by_local_user(tx, team)`, before it compares the name, and its `# Errors` say so. The team lock is held, so no role changes in between.
- `remove_member` answers `LastTeamOwner` only when neither `has_active_owner` nor `returns_to_local_user` is true. `set_member_role` keeps the first check alone. `Users::delete_user` needs nothing more, because `sole_owned_by` covers it.
- The comment on the fixed `from: TeamRole::Member` in `make_owner` stays true, because `users::get_visible` hides the local user, the one active owner who might not count. Say so there.
- The `# Errors` of `Teams::set_member_role`, `Teams::remove_member`, `Users::delete` and `Users::delete_me` say that the local user is not counted in `oidc` mode; all but the first add the exception for a team that goes back to it.
- In `Teams::set_member_role`, the comment "`user` is an owner, and so is counted" is no longer true of the local user. Replace it with one that says `user` is an owner, so the team needs another one that counts.

- [ ] **Step 6: Regenerate the cache and run the tests.**

```bash
./db.sh prepare
./db.sh test -p axon-data --test repos -- teams users
./db.sh test -p axon-auth --test services -- ownerless teams users api_key
./db.sh test -p axon-api --test api -- admin teams
./db.sh test -p axon-client --test client -- an_admin_settles_ownerless_teams
```

Expected: all pass, the F9 tests unchanged except for the data helpers.

- [ ] **Step 7: Lint and commit.** `cargo fmt --check` and `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then commit: `fix(auth): do not count the local user as a team owner in oidc mode`. The body says that an admin cannot delete a team the local user owns, and when such a team goes back to it.

---

### Task 2: An admin can demote an owner of an ownerless team

**Files:**
- Modify: `backend/crates/auth/src/teams.rs`, `backend/crates/auth/src/lib.rs`
- Modify: `backend/crates/api/src/routes/admin_teams.rs`, `backend/crates/api/src/routes/mod.rs`
- Modify: `backend/crates/client/src/api/admin.rs`
- Regenerate: `backend/openapi.json`
- Test: `backend/crates/auth/tests/services/ownerless.rs`, `backend/crates/api/tests/api/admin_teams.rs`, `backend/crates/api/tests/api/openapi.rs`, `backend/crates/client/tests/client/api.rs`

**Interfaces:**
- Consumes: `Teams::lock_ownerless` and `Teams::revoke_invites_of`, both private to `axon_auth::Teams`.
- Produces:

```rust
// axon_auth::Teams
pub async fn remove_owner(&self, p: &Principal, team: TeamId, user: UserId) -> Result<(), ServiceError>
// axon-client, beside make_team_owner
pub async fn remove_team_owner(&self, id: TeamId, user: UserId) -> Result<(), ClientError>
```

- Route: `DELETE /api/v1/admin/teams/{id}/owners/{user_id}`, handler `remove_team_owner`, no body, 204.

- [ ] **Step 1: Write the failing service tests** in `services/ownerless.rs`.

| Test | Asserts |
| --- | --- |
| `an_admin_undoes_a_wrong_promotion` | On `Scene`, with an active `mate` who joins "Crew" as `Member`: `make_owner(root, crew, heir)`; `heir` creates an invite; `root` disables `heir`. `remove_owner(root, crew, heir)` is `Ok` and `heir` is a `Member`. The audit log has one `team_invite_revoked` and a last `team_role_changed` from `owner` to `member`, both with the actor `root`. `make_owner(root, crew, mate)` is `Ok`. After `root` enables `heir`, `heir` is still a `Member` and the list is empty. |
| `an_admin_demotes_the_last_owner` | On `Scene`: `remove_owner(root, crew, owner)` is `Ok`. The list has `total` 1: "Crew" with `[shown(&heir, TeamRole::Member)]` and `can_delete`. `Users::delete(root, owner)` is `Ok`. `make_owner(root, crew, heir)` is `Ok` and the list is empty. |
| `only_an_owner_of_an_ownerless_team_is_demoted` | On `Scene`, `remove_owner` is `NotFound` for `heir` (a member), `root` (an outsider), an unknown user and an unknown team. On a team with an active owner it is `Conflict` for that owner. The number of audit rows does not change. |
| `an_admin_does_not_demote_the_local_user` | On `Switched`, after `heir` redeems the code: `remove_owner(root, crew, local)` is `NotFound` and the local user is still an `Owner`. On "Private" it is `Conflict`. |

The helper `refused` also calls `remove_owner`, so `non_admins_settle_nothing` covers a member, a pending user and a disabled admin.

- [ ] **Step 2: Write the failing route and client tests.**

- `openapi.rs`: add `("delete", "/api/v1/admin/teams/{id}/owners/{user_id}")` to `OPERATIONS`, whose length becomes 29.
- `admin_teams.rs`, a new `an_admin_demotes_an_owner`: bob owns "Core", carol is a member, and the admin disables bob. The `DELETE` for bob is 204, the list still has "Core" with carol as its only member, and `DELETE /api/v1/admin/users/{bob}` is 204. `refusals` adds the route: 409 `conflict` on "Owned" for bob, while bob is active, and 404 `not_found` on "Crew" for alice, who is no member.
- `client/tests/client/api.rs`, `an_admin_settles_ownerless_teams`: after the refused promotion of bob in "one", `remove_team_owner(one, bob)` is `Ok`; after the admin owns "one", it is 409 `Conflict`.

- [ ] **Step 3: Run them.** `./db.sh test -p axon-auth --test services -- ownerless`. Expected: it does not compile, because `remove_owner` is missing. `./db.sh test -p axon-api --test api -- admin_teams openapi`. Expected: FAIL. The route answers 404 or 405, and the spec misses an operation.

- [ ] **Step 4: Implement the service method.** `remove_owner`, below `make_owner`:

1. `p.require_admin()`, begin, `lock_ownerless`.
2. `users::get_visible` for the target, else `NotFound`: the local user and the tombstone are hidden.
3. `teams::member_role` must be `Some(TeamRole::Owner)`, else `NotFound`.
4. `teams::set_member_role` to `Member`, then `revoke_invites_of(tx, p.user_id, team, user)`.
5. Record `TeamRoleChanged` from `Owner` to `Member` with the actor `p`, and commit.

It never checks for another owner; its doc says why: `lock_ownerless` has shown that no owner counts, so the team loses nobody who could manage it. Add it to the "three admin methods" sentence at the top of `teams.rs`, which become four with three that write, and to the list in `lib.rs` that names `make_owner` and `delete_ownerless`.

- [ ] **Step 5: Implement the handler and the client method.** The handler follows `make_team_owner`, without a body: `ApiPath((id, user_id))`, and the 400 of an id that is not an id. Its descriptions:

- Summary: "Makes an owner of a team that has no active owner a member again."
- 204: "The user is a member of the team. The team had no active owner, and may now have no owner."
- 404: "There is no such team, or the user is not an owner of it."
- 409: the text Task 3 gives to `make_team_owner`.

The client method follows `make_team_owner` with `Call::delete` and no body.

- [ ] **Step 6: Regenerate and run.** No query changes, so `.sqlx` stays.

```bash
(cd backend && cargo xtask openapi && cargo xtask openapi --check)
./db.sh test -p axon-auth --test services -- ownerless
./db.sh test -p axon-api --test api -- admin_teams openapi
./db.sh test -p axon-client --test client -- an_admin_settles_ownerless_teams
```

Expected: PASS, and `git diff backend/openapi.json` shows one new operation only.

- [ ] **Step 7: Lint** as in Task 1 and commit: `feat(api): let an admin demote an owner of a team without an active owner`

---

### Task 3: The wire field, descriptions, documents and the exit

**Files:**
- Modify: `backend/crates/core/src/wire/teams.rs`, `backend/crates/api/src/convert.rs`
- Modify, descriptions only: `admin_teams.rs`, `teams.rs`, `admin.rs` and `me.rs` in `backend/crates/api/src/routes/`
- Test: `backend/crates/api/tests/api/admin_teams.rs`, `backend/crates/client/tests/client/api.rs`
- Regenerate: `backend/openapi.json`
- Modify: `docs/security.md`, `docs/deployment.md`

**Interfaces:**
- Produces, on `axon_core::wire::OwnerlessTeam`: `pub can_delete: bool`, required.

- [ ] **Step 1: Write the failing tests.**

- `an_admin_settles_a_team_and_deletes_its_owner` in `admin_teams.rs` expects `"can_delete": true` in the listed item.
- A new `a_team_of_the_local_user_is_not_deletable` there makes the local user with `users::ensure_local_admin`, its team "Crew" with `teams::create`, and the active user carol a member with `teams::add_member`. The list shows "Crew" with `can_delete` false and carol as its only member. `DELETE /api/v1/admin/teams/{crew}` with the right name is 409 `conflict`. `POST …/owners` for carol is 204, and carol's `DELETE /api/v1/teams/{crew}` with the right name is 204.
- `an_admin_settles_ownerless_teams` in `client/tests/client/api.rs` asserts `listed.items[0].can_delete`.

`./db.sh test -p axon-api --test api -- admin_teams` FAILS on the missing key. The client test does not compile until Step 2.

- [ ] **Step 2: Add the field and correct the API descriptions.** `convert::ownerless_team` maps `can_delete`.

- `OwnerlessTeam::can_delete`: "Whether an admin can delete it. False when the local user of `api_key` mode is an owner: then only an owner of the team can delete it."
- `OwnerlessTeam::members`: "Its owners and active members. The local user of `api_key` mode is left out, so a team it owns can show no owner."
- The 409 of `make_team_owner` and `remove_team_owner`: "The team has an active owner, or it is owned by the local user of `api_key` mode and has no active member besides it (`conflict`)."
- The 409 of `delete_ownerless_team`: "The team has an active owner, or the local user of `api_key` mode is an owner of it (`conflict`)."
- `TeamMember::role`: "The user's role in the team. In `oidc` mode the local user of `api_key` mode does not count as an active owner, whatever its role and status say."
- The 409 of `set_member_role` in `routes/teams.rs`: keep the text and add "In `oidc` mode the local user of `api_key` mode does not count as an active owner."
- The 422 of `set_member_role`: "The role is not known, or the user cannot own a team: they are not active, or they are the local user of `api_key` mode in `oidc` mode."
- The 409 of `remove_member` in `routes/teams.rs`, of `DELETE /admin/users/{id}` in `routes/admin.rs` and of `DELETE /me` in `routes/me.rs`: keep the text and add "In `oidc` mode the local user of `api_key` mode does not count as an active owner, unless no other OIDC member of the team is active."

Without the texts on `TeamMember::role` and `last_team_owner`, an OIDC owner who shares a team with the local user sees two active owners in `GET /teams/{id}` and is refused as the only one.

- [ ] **Step 3: Regenerate and check.**

```bash
(cd backend && cargo xtask openapi && cargo xtask openapi --check)
./db.sh test -p axon-core --test wire
./db.sh test -p axon-api --test api -- openapi admin_teams
./db.sh test -p axon-client --test client -- an_admin_settles_ownerless_teams
git diff --stat backend/openapi.json
```

Expected: PASS, and a diff of the required property `can_delete` and nine changed descriptions only (`remove_team_owner` has its 409 text since Task 2).

- [ ] **Step 4: `docs/security.md`.** In "Teams and administrators", add a paragraph that states:

- In `oidc` mode the local user of `api_key` mode does not count as an active owner, because it cannot sign in.
- After a switch from `api_key` mode, a team it shares with OIDC users can therefore be one without an active owner, which an admin can hand to an active member.
- An admin cannot delete a team the local user owns. Only an OIDC owner of the team can, who was invited into it. An admin who is an active member can make themselves an owner first, and the audit log names them for both steps.
- In a team without an active owner an admin can also make an owner a member again, which undoes a promotion. The section says that this can leave the team with no owner, and that it is refused while the team has an active owner.
- Nobody can make the local user an owner in `oidc` mode, so the teams it owns are those it created in `api_key` mode.
- When the last active OIDC member leaves such a team or is deleted, the team goes back to the local user and is reachable only in `api_key` mode.
- A team of the local user with no active OIDC member is never shown to an admin, and every action is refused for it.

The sentence there that an admin can "delete the team with everything it owns" gets the exception too, and the two sentences that speak of "both actions" speak of all three.

- [ ] **Step 5: `docs/deployment.md`.** In "Changing the mode", replace "ownership never moves between modes" with "switching never moves ownership", and add after that sentence: before a switch from `api_key` to `oidc`, nothing needs to be done for shared teams; after it, an admin makes an active member the owner of each team of the local user that has active OIDC members but no active OIDC owner; these teams are in the list of teams without an active owner. An admin cannot delete them.

- [ ] **Step 6: Final checks.** The scoped runs of Tasks 1 and 2 and of Step 3 cover what F10 changes and its consumers, so no other test runs here. If a fix is made after those runs, run the modules it touches again.

```bash
(cd backend && cargo fmt --check && cargo clippy --workspace --all-targets --all-features -- -D warnings)
./db.sh prepare && git status --short backend/.sqlx
(cd backend && cargo check -p axon --no-default-features --features server && cargo check -p axon --no-default-features --features cli)
bash tests/scripts/run.sh test_docs.sh
MSYS_NO_PATHCONV=1 docker run --rm -v "$(pwd -W):/repo:ro" -w /repo lycheeverse/lychee:0.24.2 --offline --include-fragments --no-progress 'docs/*.md' 'docs/contracts/*.md'
```

Expected: everything passes, `git status` prints nothing after `prepare`, and lychee reports `0 Errors`.

- [ ] **Step 7: Check the exit** against the "Mode switches and team owners (F10)" item of 02 Testing, and the added route against its endpoint table: name the test that covers each clause, and add one for any clause without.

- [ ] **Step 8: Commit** `feat(api): tell an admin which ownerless teams they cannot delete`, documents included, and report. No `-deferred.md` or `-verification.md` is expected. The next phase is 04 C1.

## Out of scope

- The web and app screens for the ownerless list: 04 C3 and C6.
- Teams of OIDC users in `api_key` mode. Their owners count although they cannot sign in there, so such a team is not ownerless there. The local admin can still disable its owners through the user routes and then delete it, but can never take it, because the local user is 404 as a target.
- Personal content of the local user. It stays reachable only in `api_key` mode (01).
