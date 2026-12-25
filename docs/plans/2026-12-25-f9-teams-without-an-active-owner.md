# F9: Teams Without an Active Owner Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Count team owners by `active` status everywhere, and give an admin two actions, make owner and delete, on a team that has no active owner. This closes contract 02 and unblocks 04 C1.

**Architecture:** One query in `axon-data`, "does this team have an active owner besides this user", replaces the owner count in every guard. Two new `Teams` service methods take the admin lock and then the team lock. Every enabling and disabling holds the admin lock too, so neither can slip between the check and the write. Three `/api/v1/admin/teams` routes and three client methods sit on top.

**Tech Stack:** Rust 1.100.1, sqlx on PostgreSQL 18, axum 0.8, utoipa 6. No new dependency and no schema change.

**Spec:** [Contract 02 F9](../contracts/02.%20Foundation.md#f9-teams-without-an-active-owner), with its [`axon-auth`](../contracts/02.%20Foundation.md#axon-auth) section (User administration, User deletion, Teams), the endpoint table of [`axon-api`](../contracts/02.%20Foundation.md#axon-api) and the "Teams without an active owner (F9)" item of [Testing](../contracts/02.%20Foundation.md#testing). [Contract 01 Teams](../contracts/01.%20Vision%20and%20architecture.md#teams) and [User deletion](../contracts/01.%20Vision%20and%20architecture.md#user-deletion) hold the rules behind them.

## Carried-over work

Every `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-25. No entry has an F9 trigger.

- **Not F9:** `f2-deferred` (mobile half, 04 C5), `f8-deferred` (contract 05), `i8-deferred` (contract 05 and the first release).
- **Waiting for the user, trigger met earlier:** `i4-verification`, `f6-verification` ("The API and the worker against the dev stack"), `f7-verification` and `i8-verification`. Agents do not do these.

## Checked before planning

- `count_owners` and `sole_owned_by` in `backend/crates/data/src/teams.rs` ignore the user's status, and `Teams::set_member_role` refuses only a `pending` promotion.
- `Users::update` is the only path that disables or enables a user, and it holds `users::lock_admins`.
- `./db.sh test -p axon-data --test repos -- teams users` passes at `5951f92` (30 tests), against the running `axon-postgres`.
- The SQL of the two new queries was run in a read-only transaction on the development database.

## Decisions made by this plan (review them before execution)

- **`count_owners` is removed.** A count cannot tell whether the target is one of those counted: with one active and one disabled owner, `count <= 1` would refuse the active owner who removes the disabled one, which 02 allows. `has_active_owner(team, besides)` answers the real question.
- **Order of the refusals of make owner:** no such team (404), an active owner exists (409), the target is not a member (404), the target is not active (422). The 409 comes before the membership, so the route tells an admin nothing about who belongs to a team that needs no help. Delete likewise answers 409 before it looks at the confirmation.
- **The local `api_key` user** is left out of the ownerless list and is 404 as a target, in both modes, as on the user routes. Otherwise an `oidc` admin could hand a team to an owner who cannot sign in, after which the team would no longer count as ownerless. Contract 02 does not say this yet; Task 4 adds it.
- **An admin who already is an active member may make themselves the owner.** 01 forbids only adding someone to the team.
- **The list shows four fields a member** (`user_id`, `display_name`, `email`, `role`), as 02 says, in a type of its own. `TeamMember` would also carry `status` and `joined_at`.
- **Two titles change** ("The team must keep an active owner", "A team would have no active owner"). The `code` values, which clients match on, stay.

## Global Constraints

- US English everywhere. Conventional Commits, each ending with the `Co-Authored-By` line the session gives. Work and commit directly on local `stage`; create no work branch. Never merge to `main`; do not push without the user's word.
- Paths are relative to the repository root. `cargo` runs in `backend/`; `./db.sh` and `git` run at the root.
- No `unwrap`, `expect` or `panic!` outside tests. A lint that cannot be fixed gets a scoped `#[expect(…, reason = "…")]`. Public fallible functions carry an `# Errors` section.
- Lock order: the admin lock, team rows, the user row, other rows.
- Database tests run through `./db.sh test …`, which sets `DATABASE_URL` from the vault. Never print that value.
- After a query changes, run `./db.sh prepare` before anything else compiles (`SQLX_OFFLINE=true`), and commit `backend/.sqlx/` with the change. `backend/openapi.json` is written by `cargo xtask openapi`. Neither is edited by hand.
- Tests run scoped to the crates and modules a task touches. `-p axon-server` never shares a `cargo test` invocation with another crate.
- `backend/crates/data/migrations/0001_InitialSchema.sql` does not change.

## Review Focus

- **An active owner demotes or removes a disabled co-owner.** It succeeds, although the team has one active owner. Test: `a_disabled_owner_does_not_keep_a_team` (Task 1).
- **A disabled owner is re-enabled while an admin's request waits.** Both admin actions answer 409 and change nothing. Test: `an_owner_enabled_meanwhile_wins` (Task 2).
- **The acting admin is disabled while their request waits.** The request is refused, although the cached principal is still an active admin. Test: `an_admin_disabled_while_waiting_settles_nothing` (Task 2).
- **A target who cannot be an owner:** the disabled owner themselves, a pending member, a disabled member. Each is 422, never a silent 204. Test: `only_an_active_member_is_made_owner` (Task 2).
- **Two operations with one `operationId`.** utoipa takes the id from the handler's name, and 04 C1 generates TypeScript from it, so a second `delete_team` would break the web types. Test: `operation_ids_are_unique` (Task 3).

---

### Task 1: Owners are counted by active status

**Files:**
- Modify: `backend/crates/data/src/teams.rs`, `backend/crates/data/src/users.rs` (doc comment of `delete`)
- Modify: `backend/crates/auth/src/teams.rs`, `backend/crates/auth/src/users.rs` (doc comments), `backend/crates/auth/src/error.rs`
- Regenerate: `backend/.sqlx/`
- Test: `backend/crates/data/tests/repos/teams.rs`, `backend/crates/auth/tests/services/teams.rs`, `backend/crates/auth/tests/services/users.rs`

**Interfaces:**
- Produces, in `axon_data::teams`:
  - `pub async fn has_active_owner(conn: &mut PgConnection, team: TeamId, besides: Option<UserId>) -> Result<bool, DataError>`
  - `sole_owned_by` keeps its signature with a new meaning: the teams `user` owns that have no *other active* owner.
  - `count_owners` is gone.
- Produces, in `backend/crates/auth/src/teams.rs`: `fn ensure_can_own(user: &UserRow) -> Result<(), ServiceError>` (private to the module; Task 2 uses it there).

- [ ] **Step 1: Write the failing data tests** in `repos/teams.rs`:

```rust
async fn active_owner(pool: &PgPool, team: TeamId, besides: Option<UserId>) -> bool {
    let mut connection = pool.acquire().await.unwrap();
    teams::has_active_owner(&mut connection, team, besides)
        .await
        .unwrap()
}

async fn sole(pool: &PgPool, user: UserId) -> Vec<TeamId> {
    let mut connection = pool.acquire().await.unwrap();
    teams::sole_owned_by(&mut connection, user).await.unwrap()
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_owner_does_not_count(pool: PgPool) {
    let ada = active(&pool, "ada").await;
    let bob = active(&pool, "bob").await;
    let cy = active(&pool, "cy").await;
    let team = support::team(&pool, "Team", ada.id).await;
    assert!(add(&pool, team.id, bob.id, TeamRole::Owner).await);
    assert!(add(&pool, team.id, cy.id, TeamRole::Member).await);
    assert!(active_owner(&pool, team.id, Some(ada.id)).await);
    assert_eq!(sole(&pool, ada.id).await, []);

    support::set_status(&pool, bob.id, UserStatus::Disabled).await;
    assert!(active_owner(&pool, team.id, None).await);
    assert!(active_owner(&pool, team.id, Some(bob.id)).await);
    assert!(!active_owner(&pool, team.id, Some(ada.id)).await);
    assert_eq!(sole(&pool, ada.id).await, [team.id]);
    assert_eq!(sole(&pool, bob.id).await, []);

    // With no active owner left, each disabled owner holds the team; an active member does not.
    support::set_status(&pool, ada.id, UserStatus::Disabled).await;
    assert!(!active_owner(&pool, team.id, None).await);
    assert_eq!(sole(&pool, ada.id).await, [team.id]);
    assert_eq!(sole(&pool, bob.id).await, [team.id]);
    assert_eq!(sole(&pool, cy.id).await, []);
}
```

- [ ] **Step 2: Run it.** `./db.sh test -p axon-data --test repos -- teams`. Expected: FAIL to compile, `cannot find function has_active_owner`.

- [ ] **Step 3: Implement the two queries** in `data/src/teams.rs` and remove `count_owners`:

```sql
-- has_active_owner, selected AS "found!"
SELECT EXISTS (
    SELECT 1 FROM team_members m
    JOIN users u ON u.id = m.user_id
    WHERE m.team_id = $1 AND m.role = 'owner' AND u.status = 'active'
        AND m.user_id IS DISTINCT FROM $2
)
```

`sole_owned_by`: its `NOT EXISTS` subquery joins `users` on the other owner and adds `status = 'active'`. Document on both that the status is stable only under `users::lock_admins`, and what a caller without it may see: an owner disabled a moment later, which 01 allows anyway.

In the existing data tests, the `owners` helper counts with a plain `sqlx::query_scalar`, `a_co_owner_leaving_during_a_deletion_waits_and_counts_again` asserts `!has_active_owner(…, Some(bob.id))`, and `a_deletion_during_a_co_owner_leaving_waits_and_sees_it` asserts `has_active_owner(…, Some(bob.id))`.

- [ ] **Step 4: Write the failing service tests.** In `services/teams.rs`:

```rust
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_owner_does_not_keep_a_team(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (alice, a_p) = member(&pool, "alice").await;
    let (bob, _) = member(&pool, "bob").await;
    let team = new_team(&teams, &a_p, "Crew").await;
    join(&pool, team, bob.id, TeamRole::Owner).await;
    disable(&pool, bob.id).await;
    let before = audit_rows(&pool).await;

    let leave = teams.remove_member(&a_p, team, alice.id).await;
    assert!(matches!(leave, Err(ServiceError::LastTeamOwner)), "{leave:?}");
    let demote = teams
        .set_member_role(&a_p, team, alice.id, TeamRole::Member)
        .await;
    assert!(matches!(demote, Err(ServiceError::LastTeamOwner)), "{demote:?}");
    assert_eq!(audit_rows(&pool).await, before);

    // Alice may demote the disabled owner, may not promote them again, and may remove them.
    teams
        .set_member_role(&a_p, team, bob.id, TeamRole::Member)
        .await
        .unwrap();
    let promote = teams
        .set_member_role(&a_p, team, bob.id, TeamRole::Owner)
        .await;
    assert!(is_validation(&promote), "{promote:?}");
    teams.remove_member(&a_p, team, bob.id).await.unwrap();
    assert_eq!(role_of(&pool, team, bob.id).await, None);
}

#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_owner_removes_a_disabled_co_owner(pool: PgPool) {
    let (_, teams) = service(&pool).await;
    let (_, a_p) = member(&pool, "alice").await;
    let (bob, _) = member(&pool, "bob").await;
    let team = new_team(&teams, &a_p, "Crew").await;
    join(&pool, team, bob.id, TeamRole::Owner).await;
    disable(&pool, bob.id).await;

    teams.remove_member(&a_p, team, bob.id).await.unwrap();
    assert_eq!(role_of(&pool, team, bob.id).await, None);
}
```

`disable(pool, id)` commits `users::set_status(…, UserStatus::Disabled)`. `owner_count` counts with a plain `sqlx::query_scalar`.

In `services/users.rs`:

```rust
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn a_disabled_co_owner_does_not_free_the_owner(pool: PgPool) {
    let (_, users) = service(&pool).await;
    let (_, root) = admin(&pool, "root").await;
    let (owner, owner_p) = member(&pool, "owner").await;
    let (off, _) = member(&pool, "off").await;
    let team = new_team(&pool, "crew", owner.id).await;
    let mut conn = pool.acquire().await.unwrap();
    assert!(
        teams::add_member(&mut conn, team, off.id, TeamRole::Owner)
            .await
            .unwrap()
    );
    set_status(&pool, off.id, UserStatus::Disabled).await;

    for result in [
        users.delete(&root, owner.id).await,
        users.delete_me(&owner_p, "owner").await,
    ] {
        assert!(
            matches!(&result, Err(ServiceError::SoleTeamOwner { teams }) if *teams == [team]),
            "{result:?}"
        );
    }
    // The disabled one holds nothing up while the owner is active.
    users.delete(&root, off.id).await.unwrap();
}
```

- [ ] **Step 5: Change the guards** in `auth/src/teams.rs`:

- `set_member_role`, to `Member`: refuse with `LastTeamOwner` when `!has_active_owner(tx, team, Some(user))`.
- `set_member_role`, to `Owner`: `ensure_can_own(&target)?`, which returns `Validation("only an active user can own a team")` for any status but `Active`.
- `remove_member`: refuse with `LastTeamOwner` when the removed role is `Owner` and `!has_active_owner(tx, team, Some(user))`.
- `error.rs`: `LastTeamOwner` reads "the team must keep an active owner", `SoleTeamOwner` "a team would have no active owner".
- Doc comments that say "only owner" or "no other owner" (`Teams::set_member_role`, `Teams::remove_member`, `Users::delete_me`, `Users::delete`, `axon_data::users::delete`) say "active". The `# Errors` of `Teams::set_member_role` names `Validation` for a user who is not active made an owner, not only for a pending one.

- [ ] **Step 6: Regenerate the cache and run the tests.**

```bash
./db.sh prepare
./db.sh test -p axon-data --test repos -- teams users
./db.sh test -p axon-auth --test services -- teams users
```

Expected: all pass, among them the unchanged `the_last_owner_stays`, `two_owners_demoting_or_leaving_leave_one_owner` and `deletion_guards_and_effects`.

- [ ] **Step 7: Lint and commit.** `cargo fmt --check` and `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then commit with this plan file: `fix(auth): count only active team owners`

---

### Task 2: The admin actions on an ownerless team

**Files:**
- Modify: `backend/crates/data/src/teams.rs`, `backend/crates/data/src/users.rs` (doc comment of `ADMIN_LOCK_KEY`)
- Modify: `backend/crates/auth/src/teams.rs`, `backend/crates/auth/src/users.rs`, `backend/crates/auth/src/principal.rs`, `backend/crates/auth/src/lib.rs` (the "How stale a principal can be" list)
- Regenerate: `backend/.sqlx/`
- Create: `backend/crates/auth/tests/services/ownerless.rs`
- Test: `backend/crates/data/tests/repos/teams.rs`; `backend/crates/auth/tests/services/{main,support,teams,users}.rs`

**Interfaces:**
- Consumes: `teams::has_active_owner`, `ensure_can_own` (Task 1).
- Produces, in `axon_data::teams`:

```rust
pub struct OwnerlessTeam { pub team: TeamRow, pub members: Vec<OwnerlessMember> }
pub struct OwnerlessMember {
    pub user_id: UserId,
    pub display_name: String,
    pub email: Option<String>,
    pub role: TeamRole,
}
pub async fn list_ownerless(
    conn: &mut PgConnection,
    page: Pagination,
) -> Result<ResultSet<OwnerlessTeam>, DataError>
```

- Produces, on `axon_auth::Teams`:

```rust
pub async fn list_ownerless(&self, p: &Principal, page: Pagination) -> Result<ResultSet<OwnerlessTeam>, ServiceError>
pub async fn make_owner(&self, p: &Principal, team: TeamId, user: UserId) -> Result<(), ServiceError>
pub async fn delete_ownerless(&self, p: &Principal, team: TeamId, confirm_name: &str) -> Result<(), ServiceError>
```

- Produces, in `axon_auth::principal`: `pub(crate) async fn ensure_acting_admin(conn: &mut PgConnection, actor: UserId) -> Result<(), ServiceError>`, moved from `Users` and used by both services. Its doc comment moves too, corrected in Step 5.

- [ ] **Step 1: Write the failing data test** `list_ownerless_shows_owners_and_active_members` in `repos/teams.rs`. Ada owns "Beta" and "Alpha", bob owns "Gamma". Into "Alpha" join, in this order, bob (active), a pending user, a disabled user and `support::local_admin`, all as members. Then disable ada. Assert:

```rust
let all = ownerless(&pool, 1, 50).await;
assert_eq!(all.total, 2);
assert_eq!(names(&all), ["Alpha", "Beta"]); // by name, then by id
assert_eq!(all.data[0].members, [shown(&ada, TeamRole::Owner), shown(&bob, TeamRole::Member)]);
assert_eq!(all.data[1].members, [shown(&ada, TeamRole::Owner)]);

let second = ownerless(&pool, 2, 1).await;
assert_eq!((second.total, names(&second)), (2, vec!["Beta"]));
```

Page size 0 is `DataError::InvalidPagination`. After ada is enabled again, `total` is 0 and `data` is empty.

- [ ] **Step 2: Implement `list_ownerless`** with three statements: the total, one page of teams (`ORDER BY t.name, t.id LIMIT $1 OFFSET $2`), and the members of that page's teams (`m.team_id = ANY($1)`), grouped in Rust in the order of the page. The first two share this condition:

```sql
NOT EXISTS (
    SELECT 1 FROM team_members m
    JOIN users u ON u.id = m.user_id
    WHERE m.team_id = t.id AND m.role = 'owner' AND u.status = 'active'
)
```

The members are `(m.role = 'owner' OR u.status = 'active') AND u.issuer <> LOCAL_ISSUER`, ordered by `m.created_at, m.user_id`. Bounds come from `page_bounds`. Document that the statements are not one snapshot, so a team settled meanwhile can still appear, and that its actions then answer 409.

Run `./db.sh prepare`, then `./db.sh test -p axon-data --test repos -- teams`. Expected: PASS.

- [ ] **Step 3: Share the test helpers.** Move `lock_waiters` and `wait_for_lock_waiters`, which `services/teams.rs` and `services/users.rs` each hold a copy of, into `services/support.rs`, with `pub async fn wide_context(pool: &PgPool, started: &Started) -> AuthContext` for the body `wide_teams` and `wide_service` share. Both files use the shared ones. Run `./db.sh test -p axon-auth --test services -- teams users`. Expected: PASS.

- [ ] **Step 4: Write the failing service tests** in `services/ownerless.rs`. A `Scene` helper makes the admin `root`, the team "Crew" created by the active user `owner`, and the active member `heir`, then disables `owner` through `Users::update` as `root`, which must succeed.

| Test | Asserts |
| --- | --- |
| `disabling_the_sole_owner_lists_the_team` | `list_ownerless` returns "Crew" with `owner` as owner and `heir` as member. After `owner` is enabled, `total` is 0. |
| `an_admin_makes_an_active_member_the_owner` | `users.delete(root, owner)` is `SoleTeamOwner { teams: [crew] }`; `make_owner(root, crew, heir)` is `Ok`; the role of `heir` is `Owner`, that of `owner` still `Owner`; `list_ownerless` is empty; `users.delete(root, owner)` is `Ok`. One `team_role_changed` row has actor `root`, subject user `heir` and details `{"from":"member","to":"owner"}`. |
| `an_admin_deletes_an_ownerless_team` | `delete_ownerless(root, crew, "crew")` is `Validation` and the team stays; with "Crew" it is `Ok` and the team is gone. One `team_deleted` row has actor `root`. |
| `an_active_owner_is_a_conflict` | On a team whose owner is active: `make_owner` for a member, for a user who is no member, and `delete_ownerless` with the right and with a wrong name are all `Conflict`. No audit row is written. |
| `only_an_active_member_is_made_owner` | On "Crew": `root` (no member) and an unknown id are `NotFound`; the local user (`users::ensure_local_admin`), joined as a member, is `NotFound`; `owner`, a pending member and a disabled member are `Validation`. An unknown team is `NotFound` for both actions. No role changes. |
| `an_admin_who_is_a_member_may_take_the_team` | `root` joined as a member before; `make_owner(root, crew, root)` is `Ok`. |
| `non_admins_settle_nothing` | An active member is `Forbidden`, a pending user `AccountPending`, a disabled admin `AccountDisabled`, for all three methods. |

The two races use services on `support::wide_context`:

```rust
#[sqlx::test(migrator = "axon_data::MIGRATOR")]
async fn an_owner_enabled_meanwhile_wins(pool: PgPool) {
    let scene = Scene::new(&pool).await;
    let before = audit_rows(&pool).await;
    // The enabling, as `Users::update` does it, stays open.
    let mut holder = pool.begin().await.unwrap();
    users::lock_admins(&mut holder).await.unwrap();
    users::set_status(&mut holder, scene.owner.id, UserStatus::Active)
        .await
        .unwrap()
        .unwrap();

    let promote = scene.spawn_make_owner(scene.heir.id);
    let delete = scene.spawn_delete("Crew");
    support::wait_for_lock_waiters(&pool, 2).await;
    holder.commit().await.unwrap();

    let promoted = timeout(WAIT, promote).await.unwrap().unwrap();
    assert!(matches!(promoted, Err(ServiceError::Conflict)), "{promoted:?}");
    let deleted = timeout(WAIT, delete).await.unwrap().unwrap();
    assert!(matches!(deleted, Err(ServiceError::Conflict)), "{deleted:?}");
    assert_eq!(audit_rows(&pool).await, before);
}
```

`an_admin_disabled_while_waiting_settles_nothing` has the same shape: the holder disables `root` instead, and both calls are `AccountDisabled`.

Run `./db.sh test -p axon-auth --test services -- ownerless`. Expected: FAIL to compile, no method `list_ownerless`.

- [ ] **Step 5: Implement the three methods.** `list_ownerless` calls `p.require_admin()` and the query. The other two share a private `lock_ownerless(&self, tx, p, team) -> Result<(), ServiceError>` that runs, in this order:

1. `users::lock_admins(tx)`, which every enabling and disabling holds too
2. `ensure_acting_admin(tx, p.user_id)`
3. `teams::lock(tx, team)`, `NotFound` when it is `false`
4. `Conflict` when `teams::has_active_owner(tx, team, None)`

`make_owner` then needs `teams::member_role` (`NotFound` for `None`), `users::get_visible` (`NotFound` for `None`) and `ensure_can_own`, sets the role and records `TeamRoleChanged { from: Member, to: Owner }`. The `from` is fixed because an owner who passes `ensure_can_own` would be an active owner, which step 4 excludes.

`delete_ownerless` and the existing `Teams::delete` share what follows their locks (the comparison with the name, the deletion, `TeamDeleted`) in one private function. Both new methods call `p.require_admin()` before they open the transaction.

Add both methods to the "How stale a principal can be" list in `lib.rs`: an active admin, after the admin lock and before the team lock.

Correct the comments that these methods make untrue:

- `ensure_acting_admin`: the caller holds the admin lock. The order after the last-admin guard, and the reason for it, apply to `Users` only; the team methods have no such guard.
- The module doc of `auth/src/teams.rs`: the access rule (404 for someone who is not a member, 403 without the role) is that of the members' methods. The three admin methods need an active admin instead, whether a member or not, and the two that write take the admin lock before the team lock.
- `ADMIN_LOCK_KEY` in `data/src/users.rs`: taken first by whatever can leave the deployment without an active admin, by every enabling and disabling, and by the admin actions on a team without an active owner, which rely on no status changing meanwhile.

- [ ] **Step 6: Run the tests.** `./db.sh test -p axon-auth --test services -- ownerless teams users`. Expected: PASS.

- [ ] **Step 7: Lint** as in Task 1 and commit: `feat(auth): let an admin settle a team without an active owner`

---

### Task 3: The admin team routes and the client methods

**Files:**
- Modify: `backend/crates/core/src/wire/teams.rs`, `backend/crates/core/src/wire/problem.rs`, `backend/crates/core/src/wire/enums.rs` (doc comments)
- Create: `backend/crates/api/src/routes/admin_teams.rs`
- Modify: `backend/crates/api/src/routes/{mod,admin,me,teams}.rs`, `backend/crates/api/src/convert.rs`, `backend/crates/api/src/error.rs`
- Modify: `backend/crates/client/src/api/admin.rs`
- Regenerate: `backend/openapi.json`
- Create: `backend/crates/api/tests/api/admin_teams.rs`
- Test: `backend/crates/api/tests/api/{main,admin,openapi}.rs`, `backend/crates/client/tests/client/api.rs`

**Interfaces:**
- Consumes: the three service methods and `OwnerlessTeam` (Task 2).
- Produces, in `axon_core::wire`, with the derives and `openapi` attributes of their neighbors:

```rust
pub struct OwnerlessTeamQuery { pub page: Option<u64>, pub page_size: Option<u64> } // as UserListQuery
pub struct OwnerlessTeamMember { pub user_id: UserId, pub display_name: String, pub email: Option<String>, pub role: TeamRole }
pub struct OwnerlessTeam { pub team: Team, pub members: Vec<OwnerlessTeamMember> }
pub struct OwnerlessTeamPage { pub items: Vec<OwnerlessTeam>, pub total: u64, pub page: u64, pub page_size: u64 }
pub struct MakeTeamOwnerRequest { pub user_id: UserId }
```

- Produces, on `Session<S>`: `ownerless_teams(&self, query: &OwnerlessTeamQuery) -> Result<OwnerlessTeamPage, ClientError>`, `make_team_owner(&self, id: TeamId, request: &MakeTeamOwnerRequest) -> Result<(), ClientError>`, `delete_ownerless_team(&self, id: TeamId, request: &DeleteTeamRequest) -> Result<(), ClientError>`.

| Handler | Route | Success | Problems |
| --- | --- | --- | --- |
| `list_ownerless_teams` | `GET /admin/teams/ownerless` | 200 `OwnerlessTeamPage` | 400, 401, 403, 422, 429, 503 |
| `make_team_owner` | `POST /admin/teams/{id}/owners` | 204 | 400, 401, 403, 404, 409 `conflict`, 413, 415, 422, 429, 503 |
| `delete_ownerless_team` | `DELETE /admin/teams/{id}`, body `DeleteTeamRequest` | 204 | the same |

- [ ] **Step 1: Write the failing route tests** in `tests/api/admin_teams.rs` (add the module to `main.rs`):

- `an_admin_settles_a_team_and_deletes_its_owner`: alice is the admin, bob creates "Core", carol is an active member.
  1. `DELETE /admin/users/{bob}` is 409 `sole_team_owner` with `teams == [core]`.
  2. `PATCH /admin/users/{bob}` with `{"status":"disabled"}` is 200.
  3. The list equals this body, so no other field can appear:

```rust
json!({
    "items": [{
        "team": { "id": core, "name": "Core", "created_at": created_at },
        "members": [
            { "user_id": bob.id, "display_name": "bob", "email": "bob@example.test", "role": "owner" },
            { "user_id": carol.id, "display_name": "carol", "email": "carol@example.test", "role": "member" },
        ],
    }],
    "total": 1, "page": 1, "page_size": 50,
})
```

  4. `POST /admin/teams/{core}/owners` with carol is 204, the list's `total` is 0, and `DELETE /admin/users/{bob}` is 204.
  5. `GET /admin/audit?kind=team_role_changed` holds one event with `actor_id` alice and `subject_user_id` carol.
- `an_admin_deletes_an_ownerless_team`: a wrong `confirm_name` is 422 `validation_failed`, the right one 204, the list is empty, and the `team_deleted` event names alice as its actor.
- `refusals`: on a team with an active owner, both actions are 409 `conflict`. On an ownerless one, making alice (no member) the owner is 404, and making bob (disabled) the owner 422. An unknown team is 404, a team id that is no id 400, a `POST` without `user_id` 422, and `?page_size=0` 422.

In `tests/api/admin.rs`, add the three routes to the loop of `members_get_403_on_admin_routes`, and the list path to `pending_and_disabled_admins_are_refused_on_admin_routes`.

In `tests/api/openapi.rs`, add the three operations to `OPERATIONS`, change 25 to 28 and "23 under /api/v1" to "26 under /api/v1", and add:

```rust
#[test]
fn operation_ids_are_unique() {
    let spec = serde_json::to_value(document()).unwrap();
    let mut seen = BTreeSet::new();
    for item in spec["paths"].as_object().unwrap().values() {
        for operation in item.as_object().unwrap().values() {
            let id = operation["operationId"].as_str().unwrap().to_owned();
            assert!(seen.insert(id.clone()), "two operations are named {id}");
        }
    }
    assert_eq!(seen.len(), OPERATIONS.len());
}
```

- [ ] **Step 2: Run them.** `./db.sh test -p axon-api --test api -- admin openapi`. Expected: FAIL. The new routes answer 404 `not_found`, and `the_spec_lists_every_operation` misses three operations.

- [ ] **Step 3: Implement the wire types, the conversion and the handlers.** The handlers take `RequireAdmin`, follow `routes/admin.rs` for their `#[utoipa::path]` lists (tag `admin`) and register in `routes::authenticated`. `convert::ownerless_team(&OwnerlessTeam) -> wire::OwnerlessTeam` maps the rows. The descriptions of both writes say that the team must have no active owner, and that of the `POST` that the user must already be an active member.

- [ ] **Step 4: Correct the texts that say "only owner":**

- `Problem::teams`: "For `sole_team_owner`: the teams that would have no active owner without the user. Each one needs another active owner, or must be deleted, first."
- `describe` in `error.rs`: the two titles of the Decisions.
- The 409 descriptions of `DELETE /admin/users/{id}` and `DELETE /me`: "The user is the last admin (`last_admin`), or a team would have no active owner without them (`sole_team_owner`, with the `teams`)."
- `routes/teams.rs`: "The only active owner would become a member" and "would leave or be removed"; the 422 of `set_member_role` says "a user who is not active would become an owner".
- `ErrorCode::LastTeamOwner` and `SoleTeamOwner` doc comments in `enums.rs`.

- [ ] **Step 5: Write the failing client test** `an_admin_settles_ownerless_teams` in `client/tests/client/api.rs`. The bootstrap admin and bob sign in; the admin approves bob; bob creates "one" and "two" (the first call through `until`, because his pending principal may still be cached) and invites the admin to "one", who redeems. The admin disables bob. Then:

- `ownerless_teams` with `page_size: Some(1)` returns `total` 2, `page_size` 1 and one item, "one".
- `make_team_owner(one, bob)` is an `ApiError` with 422 `ValidationFailed`; `make_team_owner(one, admin)` is `Ok`.
- `delete_ownerless_team(one, "one")` is 409 `Conflict`; `delete_ownerless_team(two, "two")` is `Ok`.
- `ownerless_teams` with no page returns `total` 0.

- [ ] **Step 6: Implement the client methods** in `client/src/api/admin.rs`, following `users`, `update_user` and `delete_team`.

- [ ] **Step 7: Regenerate and run.**

```bash
(cd backend && cargo xtask openapi && cargo xtask openapi --check)
./db.sh test -p axon-core --test wire
./db.sh test -p axon-api -- error admin openapi teams me_tokens
./db.sh test -p axon-client --test client -- api
```

Expected: PASS. `git diff --stat backend/openapi.json` shows additions and the reworded descriptions only.

- [ ] **Step 8: Lint** as in Task 1 and commit: `feat(api): add the admin routes for teams without an active owner`

---

### Task 4: Documents and the exit

**Files:**
- Modify: `docs/security.md`, `docs/deployment.md`, `docs/contracts/02. Foundation.md`

- [ ] **Step 1: `docs/security.md`.** Add a section "Teams and administrators" between "Trust boundary" and "Credentials", in prose, that states:

- A team keeps at least one active owner by its members' own actions. Disabling a user is never refused because of a team, so it can leave one without an active owner.
- For such a team, and no other, an admin can see its name and its owners and active members (name, email, role), make one of those active members an owner, or delete the team with everything it owns. While an active owner exists, both actions are refused.
- An admin cannot add anyone to a team, themselves included, so these actions open no team's private content to them. An admin who already is an active member can become its owner.
- Both actions re-read the admin and the owners under locks that a concurrent enabling or disabling also takes, and the audit log names the admin.

- [ ] **Step 2: `docs/deployment.md`.** In the reverse proxy paragraph, name `DELETE /api/v1/admin/teams/{id}` beside `DELETE /api/v1/teams/{id}` as a route that carries `confirm_name`.

- [ ] **Step 3: Contract 02.** In `axon-auth`, Teams, "Teams without an active owner":

- Change "Both recheck, under the team's lock, that no active owner exists" to "Both recheck, under the admin lock and then the team's lock, that no active owner exists", and add after that sentence: "Enabling and disabling a user hold the admin lock too, so no owner is re-enabled between the check and the change."
- Add after the sentence on 404: "A member who is not `active` is 422 `validation_failed`. The synthetic `api_key` user is left out of the list and is 404 as a target, as on the user routes, because it could not act as owner in `oidc` mode."

- [ ] **Step 4: Final checks.** No tests run again here: the scoped runs of Tasks 1 to 3 cover every area F9 changes and its consumers, and this task changes only documents. `axon-server` only composes the crates, and clippy builds it. If a fix is made after those runs, run the modules it touches again.

```bash
(cd backend && cargo fmt --check && cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo xtask openapi --check)
./db.sh prepare && git status --short backend/.sqlx
(cd backend && cargo check -p axon --no-default-features --features server && cargo check -p axon --no-default-features --features cli)
bash tests/scripts/run.sh test_docs.sh
MSYS_NO_PATHCONV=1 docker run --rm -v "$(pwd -W):/repo:ro" -w /repo lycheeverse/lychee:0.24.2 --offline --include-fragments --no-progress 'docs/*.md' 'docs/contracts/*.md'
```

Expected: everything passes, `git status` prints nothing after `prepare`, and lychee reports `0 Errors`.

- [ ] **Step 5: Check the exit** against the "Teams without an active owner (F9)" item of 02 Testing: name the test that covers each clause. Add a test for any clause without one. "Be removed" needs no test of its own: only an active owner can remove someone else, so the last active owner can be removed only by themselves, which is the leave case of `a_disabled_owner_does_not_keep_a_team`.

- [ ] **Step 6: Commit** `docs: describe what an admin can do to a team`

- [ ] **Step 7: Report.** No `-deferred.md` or `-verification.md` is expected; write one only for an issue that cannot be fixed here. The next phase is 04 C1, which this unblocks.

## Out of scope

- The web and app screens for these routes: 04 C3 and C6.
- The local `api_key` user made an owner by a team owner. `Teams::set_member_role` still allows it, because that user is `active` and 01 counts owners by status alone. If the other owners then leave, an `oidc` deployment has a team that nobody can manage and that does not count as ownerless. It takes a local user who joined by invite in `api_key` mode, and the team is reachable again in that mode. **Correction (2026-12-25, F9 review):** it takes less than that. A team the local user creates in `api_key` mode, with an invite redeemed after the switch to `oidc`, ends the same way. 02 F10 closes both ([plan](2026-12-25-f10-mode-switches-and-team-owners.md)).
- Open invites of a disabled owner. 01 ends an invite when its creator leaves, is removed, is demoted or is deleted, and disabling is none of these. The new owner can revoke them, and demoting or removing the disabled owner revokes them too.
