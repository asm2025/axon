//! The owner a request works on.

use crate::{Actor, OwnerId, TeamId};

/// Who acts and whose content they act on. The fields are private, so a scope is only built by
/// [`OwnerScope::personal`] or [`OwnerScope::team`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnerScope {
    actor: Actor,
    owner: OwnerId,
}

impl OwnerScope {
    /// The actor's own content.
    #[must_use]
    pub fn personal(actor: Actor) -> Self {
        Self {
            actor,
            owner: OwnerId::from(actor.user_id()),
        }
    }

    /// A team's content. Only the F6 `Scope` extractor and the services build a team scope, after
    /// checking membership and team role. `clippy.toml` disallows this method, so each allowed call
    /// site carries a scoped `#[expect(clippy::disallowed_methods)]`, and `tests/constructor_guard.rs`
    /// limits where that expect may appear.
    #[must_use]
    pub fn team(actor: Actor, team: TeamId) -> Self {
        Self {
            actor,
            owner: OwnerId::from(team),
        }
    }

    /// The acting user.
    #[must_use]
    pub const fn actor(self) -> Actor {
        self.actor
    }

    /// The owner of the content in scope.
    #[must_use]
    pub const fn owner(self) -> OwnerId {
        self.owner
    }

    /// Whether the scope is the actor's own content rather than a team's.
    #[must_use]
    pub fn is_personal(self) -> bool {
        self.owner == OwnerId::from(self.actor.user_id())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OwnerId, SequentialIdGenerator, TeamId, UserId, UserRole};

    #[expect(clippy::disallowed_methods, reason = "tests build actors directly")]
    fn actor_and_team() -> (Actor, TeamId) {
        let g = SequentialIdGenerator::new();
        let actor = Actor::new(UserId::generate(&g), UserRole::Member);
        (actor, TeamId::generate(&g))
    }

    #[test]
    fn personal_scope_owner_is_actor_user() {
        let (actor, _) = actor_and_team();
        let scope = OwnerScope::personal(actor);
        assert_eq!(scope.owner(), OwnerId::from(actor.user_id()));
        assert_eq!(scope.actor(), actor);
        assert!(scope.is_personal());
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "tests build team scopes directly"
    )]
    fn team_scope_owner_is_team() {
        let (actor, team) = actor_and_team();
        let scope = OwnerScope::team(actor, team);
        assert_eq!(scope.owner(), OwnerId::from(team));
        assert_eq!(scope.actor(), actor);
        assert!(!scope.is_personal());
    }
}
