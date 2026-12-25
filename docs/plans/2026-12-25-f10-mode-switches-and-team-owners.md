# F10: Mode Switches and Team Owners Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In `oidc` mode, stop counting the local `api_key` user as a team owner, so that an admin can settle a team it shares with OIDC users.

**Architecture:** The owner queries in `axon-data` take `include_local`, as `users::count_active_admins` already does, and `axon-auth` passes it from the auth mode. A new query, `is_ownerless`, holds the same condition as the ownerless list, so the two admin actions accept exactly the teams the list shows.

**Tech Stack:** Rust, sqlx on PostgreSQL 18, axum, utoipa. No new dependency, no schema change, no new route or wire field.

**Spec:** [Contract 02 F10](../contracts/02.%20Foundation.md#f10-mode-switches-and-team-owners), with "Mode switches and team owners" under Teams in its [`axon-auth`](../contracts/02.%20Foundation.md#axon-auth) section and under [Testing](../contracts/02.%20Foundation.md#testing). [Contract 01 Teams](../contracts/01.%20Vision%20and%20architecture.md#teams) holds the rule.

## Carried-over work

Every `docs/plans/*-deferred.md` and `*-verification*.md` was scanned on 2026-12-25. No entry has an F10 trigger. `i4-verification`, `f6-verification`, `f7-verification` and `i8-verification` still wait for the user, as the F9 plan says.

## Checked before planning

A throwaway test on `263cd7d` showed the gap: the local user creates a team and an invite in `api_key` mode, and an OIDC user redeems it in `oidc` mode. `list_ownerless` then returns 0 teams, and `make_owner` and `delete_ownerless` are `Conflict`. Once the OIDC user is an owner too, they can leave, and the team is stuck again.

## Decisions made by this plan (review them before execution)

- **What "without an active owner" means.** No owner counts, and at least one OIDC user is an owner (of any status) or an active member. That is the member condition of the list, so every listed team shows at least one person. The disabled OIDC owner is included on purpose: `sole_owned_by` refuses to delete them, so their team must be one an admin can settle.
- **A team only the local user can use is not listed**, and both actions answer 409 for it. 01 leaves such content to `api_key` mode.
- **A `pending` OIDC member alone does not list a team.** It appears once an admin approves them.
- **An admin may delete a listed team although the local user owns it.** This is the one place where an `oidc` admin can remove something of the local user's, and the reason 01 changed.
- **An OIDC owner may still make the local user an owner.** It changes no count in `oidc` mode, and prepares a team for a switch to `api_key` mode.
- **An OIDC owner whose only co-owner is the local user can no longer leave the team to it** in `oidc` mode. They make another member an owner, or delete the team.

## Global Constraints

- US English everywhere. Conventional Commits, each ending with the `Co-Authored-By` line the session gives. Work and commit directly on local `stage`; create no work branch. Never merge to `main`; do not push without the user's word.
- Paths are relative to the repository root. `cargo` runs in `backend/`; `./db.sh` and `git` run at the root.
- No `unwrap`, `expect` or `panic!` outside tests. Public fallible functions carry an `# Errors` section.
- Lock order is unchanged: the admin lock, team rows, the user row, other rows.
- Database tests run through `./db.sh test …`, which sets `DATABASE_URL` from the vault. Never print that value.
- After a query changes, run `./db.sh prepare` before anything else compiles, and commit `backend/.sqlx/` with the change. `backend/openapi.json` is written by `cargo xtask openapi`. Neither is edited by hand.
- Tests run scoped to the crates and modules a task touches.

## Review Focus

- **The last OIDC owner leaves, is demoted or is deleted while the local user is the other owner.** Refused. Test: `the_local_user_does_not_keep_a_team`.
- **A disabled OIDC owner shares a team with the local user, and nobody else is in it.** Their deletion is refused, so an admin must be able to delete the team first. Test: `a_disabled_co_owner_of_the_local_user_is_never_stuck`.
- **An admin calls the actions on the local user's own team by id.** 409 for both, and nothing changes. Test: `a_team_of_the_local_user_alone_stays_with_it`.
- **The only OIDC member is still `pending`.** Not listed until approved. Test: `a_team_is_listed_once_its_member_is_approved`.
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
```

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
| `an_admin_deletes_a_team_shared_with_the_local_user` | `heir` redeems the code. `delete_ownerless(root, crew, "Crew")` is `Ok` and the team is gone. "Private" still exists. |
| `a_team_of_the_local_user_alone_stays_with_it` | Nobody redeems the code. The list has `total` 0. On "Private", `make_owner` for `root` and `delete_ownerless` with the right name are both `Conflict`. The number of audit rows does not change. |
| `a_team_is_listed_once_its_member_is_approved` | A `pending` user redeems the code: `total` is 0 and `delete_ownerless(root, crew, "Crew")` is `Conflict`. `root` sets them `Active` through `Users::update`: `total` is 1. |
| `the_local_user_does_not_keep_a_team` | `heir` joins "Crew" as `Owner` through `join`. `heir` leaving and `heir` demoting themselves are `LastTeamOwner`; `Users::delete(root, heir)` and `Users::delete_me(heir, "heir")` are `SoleTeamOwner { teams: [crew] }`. Then, on `api_key.ctx`: `list_ownerless` for the local user has `total` 0, and the local user makes `heir` a `Member`, which is `Ok`. |
| `a_disabled_co_owner_of_the_local_user_is_never_stuck` | `heir` joins "Crew" as `Owner`, and `root` disables them through `Users::update`. The list shows "Crew" with `[shown(&heir, TeamRole::Owner)]`. `Users::delete(root, heir)` is `SoleTeamOwner { teams: [crew] }`; after `delete_ownerless(root, crew, "Crew")` it is `Ok`. |

- [ ] **Step 2: Run them.** `./db.sh test -p axon-auth --test services -- ownerless`. Expected: the nine F9 tests pass. `a_team_of_the_local_user_alone_stays_with_it` passes too, because it pins what must not change. The other five new tests FAIL on an assertion.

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
    assert_eq!(ownerless(&pool, 1, 50, true).await.total, 0);

    let both = support::team(&pool, "Both", ada.id).await;
    assert!(add(&pool, both.id, local.id, TeamRole::Owner).await);
    assert!(!active_owner(&pool, both.id, ada.id, false).await);
    assert!(active_owner(&pool, both.id, ada.id, true).await);
    assert_eq!(sole(&pool, ada.id, false).await, [both.id]);
    assert_eq!(sole(&pool, ada.id, true).await, []);
}
```

The helpers `active_owner`, `sole` and `ownerless` pass the new parameter on, and `is_ownerless` is a new one like them. In the existing data tests:

- Calls pass `include_local: false`. No local user owns a team in them, so their results stay.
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
) AND EXISTS (
    SELECT 1 FROM team_members m
    JOIN users u ON u.id = m.user_id
    WHERE m.team_id = t.id AND (m.role = 'owner' OR u.status = 'active')
        AND u.issuer <> $m
)
```

- `is_ownerless` returns `false` for a team that does not exist. Its caller has locked the team, so knows that it does.
- Document `include_local` in the words of `count_active_admins` ("which is for `api_key` mode"). Say on `is_ownerless` that its condition is that of `list_ownerless` and must change with it, and that the status is stable only under `users::lock_admins`.

- [ ] **Step 5: Pass the mode from `axon-auth`.**

- `AuthContext::counts_local_user` compares `settings.mode` with `AuthMode::ApiKey`. `Users::ensure_another_admin` uses it in place of its own comparison.
- `Teams::set_member_role`, `Teams::remove_member`, `Teams::list_ownerless` and `Users::delete_user` pass it on.
- `lock_ownerless` answers `Conflict` when `!teams::is_ownerless(tx, team, …)`. Its comment, and the `# Errors` of `make_owner` and `delete_ownerless`, say that a team only the local user can use is a conflict too.
- The comment on the fixed `from: TeamRole::Member` in `make_owner` stays true, because `users::get_visible` hides the local user, the one active owner who might not count. Say so there.
- The `# Errors` of `set_member_role` and `remove_member` say that the local user is not counted in `oidc` mode.

- [ ] **Step 6: Regenerate the cache and run the tests.**

```bash
./db.sh prepare
./db.sh test -p axon-data --test repos -- teams users
./db.sh test -p axon-auth --test services -- ownerless teams users api_key
./db.sh test -p axon-api --test api -- admin teams
```

Expected: all pass, the F9 tests unchanged except for the data helpers.

- [ ] **Step 7: Lint and commit.** `cargo fmt --check` and `cargo clippy --workspace --all-targets --all-features -- -D warnings`, then commit: `fix(auth): do not count the local user as a team owner in oidc mode`

---

### Task 2: Descriptions, documents and the exit

**Files:**
- Modify: `backend/crates/core/src/wire/teams.rs`, `backend/crates/api/src/routes/admin_teams.rs` (descriptions only)
- Regenerate: `backend/openapi.json`
- Modify: `docs/security.md`, `docs/deployment.md`

- [ ] **Step 1: Correct the API descriptions.**

- `OwnerlessTeam::members`: "Its owners and active members. The local user of `api_key` mode is left out, so a team it owns can show no owner."
- The 409 of `make_team_owner` and `delete_ownerless_team`: "The team has an active owner, or only the local user of `api_key` mode can use it (`conflict`)."

- [ ] **Step 2: Regenerate and check.**

```bash
(cd backend && cargo xtask openapi && cargo xtask openapi --check)
./db.sh test -p axon-api --test api -- openapi
git diff --stat backend/openapi.json
```

Expected: PASS, and a diff of three descriptions only.

- [ ] **Step 3: `docs/security.md`.** In "Teams and administrators", add a paragraph that states:

- In `oidc` mode the local user of `api_key` mode does not count as an active owner, because it cannot sign in.
- After a switch from `api_key` mode, a team it shares with OIDC users can therefore be one without an active owner, which an admin can hand to an active member or delete.
- A team that only the local user can use is never shown to an admin, and both actions are refused for it.

- [ ] **Step 4: `docs/deployment.md`.** In "Changing the mode", replace "ownership never moves between modes" with "switching never moves ownership", and add after that sentence: before a switch from `api_key` to `oidc`, nothing needs to be done for shared teams; after it, an admin settles each team that the local user owned and OIDC users belong to, under the teams without an active owner.

- [ ] **Step 5: Final checks.** The scoped runs of Task 1 and Step 2 cover what F10 changes and its consumers, so no other test runs here. If a fix is made after those runs, run the modules it touches again.

```bash
(cd backend && cargo fmt --check && cargo clippy --workspace --all-targets --all-features -- -D warnings)
./db.sh prepare && git status --short backend/.sqlx
(cd backend && cargo check -p axon --no-default-features --features server && cargo check -p axon --no-default-features --features cli)
bash tests/scripts/run.sh test_docs.sh
MSYS_NO_PATHCONV=1 docker run --rm -v "$(pwd -W):/repo:ro" -w /repo lycheeverse/lychee:0.24.2 --offline --include-fragments --no-progress 'docs/*.md' 'docs/contracts/*.md'
```

Expected: everything passes, `git status` prints nothing after `prepare`, and lychee reports `0 Errors`.

- [ ] **Step 6: Check the exit** against the "Mode switches and team owners (F10)" item of 02 Testing: name the test that covers each clause, and add one for any clause without.

- [ ] **Step 7: Commit** `docs: describe what a mode switch does to a team`, and report. No `-deferred.md` or `-verification.md` is expected. The next phase is 04 C1.

## Out of scope

- The web and app screens for the ownerless list: 04 C3 and C6.
- Teams of OIDC users in `api_key` mode. Their owners count although they cannot sign in there, so the local admin cannot take or delete them.
- Personal content of the local user. It stays reachable only in `api_key` mode (01).
