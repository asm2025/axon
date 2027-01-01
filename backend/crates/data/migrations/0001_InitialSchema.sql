-- The only migration until the first release: each change edits it in place, and every database is
-- emptied afterwards (01, "Data model"; 03, "db details"). After that release, migrations are only
-- added.

CREATE TABLE owners (
    id uuid PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('user', 'team')),
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE users (
    id uuid PRIMARY KEY REFERENCES owners ON DELETE CASCADE,
    issuer text NOT NULL,
    subject text NOT NULL,
    email text,
    email_verified boolean NOT NULL DEFAULT false,
    display_name text NOT NULL CHECK (display_name <> ''),
    role text NOT NULL CHECK (role IN ('admin', 'member')),
    status text NOT NULL CHECK (status IN ('pending', 'active', 'disabled')),
    last_seen_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (issuer, subject)
);

CREATE TABLE teams (
    id uuid PRIMARY KEY REFERENCES owners ON DELETE CASCADE,
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE team_members (
    team_id uuid REFERENCES teams ON DELETE CASCADE,
    user_id uuid REFERENCES users ON DELETE CASCADE,
    role text NOT NULL CHECK (role IN ('owner', 'member')),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (team_id, user_id)
);
CREATE INDEX ON team_members (user_id);

CREATE TABLE team_invites (
    id uuid PRIMARY KEY,
    team_id uuid NOT NULL REFERENCES teams ON DELETE CASCADE,
    code_hash bytea NOT NULL UNIQUE CHECK (octet_length(code_hash) = 32),
    email text,
    created_by uuid NOT NULL REFERENCES users,
    expires_at timestamptz NOT NULL,
    redeemed_by uuid REFERENCES users,
    redeemed_at timestamptz,
    revoked_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((redeemed_by IS NULL) = (redeemed_at IS NULL))
);
CREATE INDEX ON team_invites (team_id);
CREATE INDEX ON team_invites (created_by);
CREATE INDEX ON team_invites (redeemed_by);

CREATE TABLE gateway_tokens (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users ON DELETE CASCADE,
    team_id uuid,
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    prefix text NOT NULL CHECK (char_length(prefix) = 12),
    hash bytea NOT NULL UNIQUE CHECK (octet_length(hash) = 32),
    expires_at timestamptz,
    last_used_at timestamptz,
    revoked_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (team_id, user_id) REFERENCES team_members (team_id, user_id) ON DELETE CASCADE
);
CREATE INDEX ON gateway_tokens (user_id);
CREATE INDEX ON gateway_tokens (team_id, user_id);

CREATE TABLE providers (
    id text PRIMARY KEY CHECK (id <> ''),
    enabled boolean NOT NULL,
    experimental boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE provider_credentials (
    id uuid PRIMARY KEY,
    owner_id uuid NOT NULL REFERENCES owners ON DELETE CASCADE,
    provider_id text NOT NULL REFERENCES providers (id),
    label text NOT NULL CHECK (char_length(label) BETWEEN 1 AND 100),
    secret bytea CHECK (secret IS NULL OR octet_length(secret) > 0),
    config jsonb NOT NULL DEFAULT '{}',
    settings jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(settings) = 'object'),
    hint text,
    status text NOT NULL CHECK (status IN ('valid', 'auth_failed', 'unchecked')),
    is_default boolean NOT NULL DEFAULT false,
    revision bigint NOT NULL DEFAULT 1 CHECK (revision > 0),
    checked_at timestamptz,
    rotated_at timestamptz,
    notice_accepted_at timestamptz,
    created_by uuid NOT NULL REFERENCES users,
    updated_by uuid NOT NULL REFERENCES users,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (id, owner_id, provider_id)
);
CREATE UNIQUE INDEX provider_credentials_one_default
    ON provider_credentials (owner_id, provider_id) WHERE is_default;
CREATE INDEX ON provider_credentials (owner_id, provider_id);
CREATE INDEX ON provider_credentials (created_by);
CREATE INDEX ON provider_credentials (updated_by);

-- No foreign key to `providers`: the catalog also holds models of providers this build lacks.
-- A NULL capability is unknown, not missing.
CREATE TABLE models (
    provider_id text NOT NULL CHECK (provider_id <> ''),
    model_id text NOT NULL CHECK (char_length(model_id) BETWEEN 1 AND 200),
    display_name text CHECK (display_name <> ''),
    vision boolean,
    documents boolean,
    tools boolean,
    json_schema boolean,
    reasoning boolean,
    reasoning_efforts text[] CHECK (
        reasoning_efforts <@ ARRAY['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max']
    ),
    context_window integer CHECK (context_window > 0),
    max_output_tokens integer CHECK (max_output_tokens > 0),
    source_date date NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (provider_id, model_id)
);

CREATE TABLE routes (
    id uuid PRIMARY KEY,
    owner_id uuid NOT NULL REFERENCES owners ON DELETE CASCADE,
    alias text NOT NULL CHECK (alias ~ '^[a-z0-9][a-z0-9._-]{0,99}$'),
    created_by uuid NOT NULL REFERENCES users,
    updated_by uuid NOT NULL REFERENCES users,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (owner_id, alias),
    UNIQUE (id, owner_id)
);
CREATE INDEX ON routes (created_by);
CREATE INDEX ON routes (updated_by);

-- A step without a `credential_id` uses the owner's default key. The second foreign key keeps a
-- step from naming a key of another owner or provider.
CREATE TABLE route_steps (
    id uuid PRIMARY KEY,
    route_id uuid NOT NULL,
    owner_id uuid NOT NULL,
    position integer NOT NULL CHECK (position >= 0),
    provider_id text NOT NULL CHECK (provider_id <> ''),
    model_id text NOT NULL CHECK (char_length(model_id) BETWEEN 1 AND 200),
    credential_id uuid,
    UNIQUE (route_id, position),
    FOREIGN KEY (route_id, owner_id) REFERENCES routes (id, owner_id) ON DELETE CASCADE,
    FOREIGN KEY (credential_id, owner_id, provider_id)
        REFERENCES provider_credentials (id, owner_id, provider_id) ON DELETE CASCADE
);
CREATE INDEX ON route_steps (credential_id);

CREATE TABLE usage_events (
    id uuid PRIMARY KEY,
    occurred_at timestamptz NOT NULL DEFAULT now(),
    actor_id uuid NOT NULL REFERENCES users,
    owner_id uuid NOT NULL REFERENCES owners ON DELETE CASCADE,
    front_door text NOT NULL CHECK (front_door IN (
        'openai_chat',
        'openai_responses',
        'anthropic_messages'
    )),
    requested_model text NOT NULL CHECK (char_length(requested_model) BETWEEN 1 AND 300),
    provider_id text CHECK (provider_id <> ''),
    model_id text CHECK (char_length(model_id) BETWEEN 1 AND 200),
    input_tokens bigint NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
    output_tokens bigint NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
    cached_input_tokens bigint NOT NULL DEFAULT 0 CHECK (cached_input_tokens >= 0),
    tokens_estimated boolean NOT NULL DEFAULT false,
    ttft_ms integer CHECK (ttft_ms >= 0),
    total_ms integer NOT NULL CHECK (total_ms >= 0),
    steps_tried integer NOT NULL DEFAULT 0 CHECK (steps_tried >= 0),
    outcome text NOT NULL CHECK (outcome IN ('succeeded', 'failed', 'canceled')),
    error_code text CHECK (error_code <> ''),
    CHECK ((provider_id IS NULL) = (model_id IS NULL))
);
CREATE INDEX ON usage_events (owner_id, occurred_at);
CREATE INDEX ON usage_events (occurred_at);
CREATE INDEX ON usage_events (actor_id);

-- No foreign keys: the history outlives the users and teams it names.
CREATE TABLE audit_log (
    id uuid PRIMARY KEY,
    occurred_at timestamptz NOT NULL DEFAULT now(),
    kind text NOT NULL CHECK (kind IN (
        'user_provisioned',
        'bootstrap_admin_granted',
        'user_approved',
        'user_disabled',
        'user_enabled',
        'role_changed',
        'user_deleted',
        'gateway_token_created',
        'gateway_token_revoked',
        'team_created',
        'team_renamed',
        'team_deleted',
        'team_invite_created',
        'team_invite_revoked',
        'team_member_joined',
        'team_member_removed',
        'team_member_left',
        'team_role_changed',
        'provider_key_created',
        'provider_key_rotated',
        'provider_key_deleted',
        'provider_enabled',
        'provider_disabled'
    )),
    actor_id uuid NOT NULL,
    subject_user_id uuid,
    subject_team_id uuid,
    subject_id uuid,
    details jsonb NOT NULL DEFAULT '{}'
);
CREATE INDEX ON audit_log (occurred_at);
CREATE INDEX ON audit_log (actor_id);
CREATE INDEX ON audit_log (subject_user_id);

CREATE TABLE worker_tasks (
    name text PRIMARY KEY,
    next_run_at timestamptz NOT NULL,
    last_started_at timestamptz,
    last_finished_at timestamptz,
    last_outcome text CHECK (last_outcome IN ('succeeded', 'failed'))
);

-- The tombstone user. What a deleted user created for others points at it; it never signs in.
INSERT INTO owners (id, kind) VALUES ('00000000-0000-7000-8000-000000000000', 'user');
INSERT INTO users (id, issuer, subject, display_name, role, status) VALUES (
    '00000000-0000-7000-8000-000000000000',
    'axon:tombstone',
    'tombstone',
    'Deleted user',
    'member',
    'disabled'
);
