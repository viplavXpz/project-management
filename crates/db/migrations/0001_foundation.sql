-- Foundation schema: tenancy, identity, roles/capabilities, minimal projects, auth state, audit.
--
-- Conventions
-- * Everything lives in schema `app`, owned by xp_migrator (the role running migrations).
-- * Every tenant-owned row carries `studio_id uuid not null`; foreign keys between tenant rows
--   include studio_id (composite keys), so a row can never point into another studio.
-- * `created_at` defaults to now(); every other instant (expiry, last seen, sent at, audit at)
--   is supplied by the application's Clock (ruling R8).
-- * Identifiers (email, phone) are stored normalised by the application
--   (domain::identifier); email is citext so uniqueness is also case-insensitive.
-- Row-level security, helper functions and grants are in 0002_rls.sql.

create schema app;

-- citext is installed in `public` so its type is visible to sessions under the default
-- search_path (sqlx then decodes it as String). `public` is writable only by the database
-- owner (xp_migrator), never by xp_app. SECURITY DEFINER functions pin search_path to
-- `app, pg_temp`, so they name citext and its operators schema-qualified (public.citext,
-- OPERATOR(public.=)).
create extension if not exists citext with schema public;

create table app.studios (
    id         uuid primary key default uuidv7(),
    name       text not null check (btrim(name) <> ''),
    timezone   text not null default 'Asia/Kolkata',
    created_at timestamptz not null default now()
);

create table app.users (
    id             uuid primary key default uuidv7(),
    studio_id      uuid not null references app.studios (id),
    side           text not null check (side in ('studio', 'client')),
    display_name   text not null check (btrim(display_name) <> ''),
    email          public.citext null,
    -- E.164, as produced by domain::identifier.
    phone          text null check (phone ~ '^\+[1-9][0-9]{6,14}$'),
    -- Google `sub` (stable account id). Studio staff have one once they sign in; freelancers
    -- (code sign-in) do not, which is enforced by the application.
    google_sub     text null unique,
    status         text not null default 'invited'
                   check (status in ('invited', 'active', 'deactivated')),
    deactivated_at timestamptz null,
    -- Maintained by app.auth_create_session / app.auth_touch_session (sessions are not
    -- readable by xp_app).
    last_active_at timestamptz null,
    created_at     timestamptz not null default now(),
    unique (id, studio_id),
    unique (id, studio_id, side),
    unique (studio_id, email),
    unique (studio_id, phone),
    check (email is not null or phone is not null),
    check (side = 'studio' or google_sub is null),
    check ((status = 'deactivated') = (deactivated_at is not null))
);

create table app.client_companies (
    id         uuid primary key default uuidv7(),
    studio_id  uuid not null references app.studios (id),
    name       text not null check (btrim(name) <> ''),
    created_at timestamptz not null default now(),
    unique (id, studio_id)
);

create table app.client_users (
    user_id           uuid primary key,
    studio_id         uuid not null references app.studios (id),
    -- Pins the referenced user to the client side via the composite foreign key.
    side              text not null default 'client' check (side = 'client'),
    client_company_id uuid not null,
    created_at        timestamptz not null default now(),
    foreign key (user_id, studio_id, side) references app.users (id, studio_id, side) on delete cascade,
    foreign key (client_company_id, studio_id) references app.client_companies (id, studio_id)
);
create index client_users_company_idx on app.client_users (client_company_id);

create table app.roles (
    id            uuid primary key default uuidv7(),
    studio_id     uuid not null references app.studios (id),
    side          text not null check (side in ('studio', 'client')),
    name          text not null check (btrim(name) <> ''),
    project_scope text null check (project_scope in ('all', 'assigned')),
    is_builtin    boolean not null default false,
    builtin_key   text null check (builtin_key in
                  ('admin', 'lead', 'artist', 'freelancer', 'client_lead', 'client_reviewer')),
    created_at    timestamptz not null default now(),
    unique (id, studio_id),
    unique (id, studio_id, side),
    unique (studio_id, side, name),
    unique (studio_id, builtin_key),
    -- Studio roles say which projects they reach; client roles always act per project.
    check ((side = 'studio') = (project_scope is not null)),
    check (is_builtin = (builtin_key is not null)),
    check (builtin_key is null
           or side = case when builtin_key in ('client_lead', 'client_reviewer')
                          then 'client' else 'studio' end)
);

create table app.role_capabilities (
    role_id    uuid not null,
    studio_id  uuid not null references app.studios (id),
    -- Dotted key from domain::Cap (e.g. 'project.view'); validated by the application.
    cap_key    text not null check (cap_key ~ '^[a-z][a-z_]*\.[a-z][a-z_]*$'),
    created_at timestamptz not null default now(),
    primary key (role_id, cap_key),
    foreign key (role_id, studio_id) references app.roles (id, studio_id) on delete cascade
);

create table app.studio_memberships (
    user_id        uuid primary key,
    studio_id      uuid not null references app.studios (id),
    -- Pins both the user and the role to the studio side via composite foreign keys.
    side           text not null default 'studio' check (side = 'studio'),
    role_id        uuid not null,
    is_freelancer  boolean not null default false,
    -- Freelancer access ends at 23:59:59 Asia/Kolkata on this date (evaluated by the app).
    access_ends_on date null,
    created_at     timestamptz not null default now(),
    foreign key (user_id, studio_id, side) references app.users (id, studio_id, side) on delete cascade,
    foreign key (role_id, studio_id, side) references app.roles (id, studio_id, side),
    check (is_freelancer = (access_ends_on is not null))
);
create index studio_memberships_role_idx on app.studio_memberships (role_id);

-- Minimal; Plan 2 extends.
create table app.projects (
    id                uuid primary key default uuidv7(),
    studio_id         uuid not null references app.studios (id),
    client_company_id uuid not null,
    code              text not null check (btrim(code) <> ''),
    name              text not null check (btrim(name) <> ''),
    created_at        timestamptz not null default now(),
    unique (id, studio_id),
    unique (studio_id, code),
    foreign key (client_company_id, studio_id) references app.client_companies (id, studio_id)
);
create index projects_company_idx on app.projects (client_company_id);

create table app.project_members (
    project_id uuid not null,
    user_id    uuid not null,
    studio_id  uuid not null references app.studios (id),
    -- Set for client members (their client role on this project); null for studio assignees.
    role_id    uuid null,
    -- Pins role_id (when set) to a client role via the composite foreign key.
    role_side  text not null default 'client' check (role_side = 'client'),
    status     text not null default 'invited' check (status in ('invited', 'active', 'removed')),
    created_at timestamptz not null default now(),
    primary key (project_id, user_id),
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade,
    foreign key (role_id, studio_id, role_side) references app.roles (id, studio_id, side)
);
create index project_members_user_idx on app.project_members (user_id) where status = 'active';
create index project_members_role_idx on app.project_members (role_id);

-- Invitations carry no token: a pending invitation is matched only by (studio, normalised
-- identifier) when the invitee completes a normal sign-in (ruling R4; no link authenticates).
create table app.invitations (
    id          uuid primary key default uuidv7(),
    studio_id   uuid not null references app.studios (id),
    side        text not null check (side in ('studio', 'client')),
    -- Normalised email or E.164 phone.
    identifier  text not null check (btrim(identifier) <> ''),
    -- The invitee's users row, created at invite time (ruling R5).
    user_id     uuid not null,
    role_id     uuid not null,
    project_id  uuid null,
    invited_by  uuid not null,
    expires_at  timestamptz not null,
    accepted_at timestamptz null,
    revoked_at  timestamptz null,
    created_at  timestamptz not null default now(),
    foreign key (user_id, studio_id, side) references app.users (id, studio_id, side),
    -- The role must be on the invitation's side.
    foreign key (role_id, studio_id, side) references app.roles (id, studio_id, side),
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    foreign key (invited_by, studio_id) references app.users (id, studio_id),
    -- Client invitations are to a project; studio invitations are studio-wide.
    check ((side = 'client') = (project_id is not null)),
    check (accepted_at is null or revoked_at is null)
);
create index invitations_pending_idx on app.invitations (studio_id, identifier)
    where accepted_at is null and revoked_at is null;
create index invitations_user_idx on app.invitations (user_id);

-- Not accessible to xp_app; only via the app.auth_*session* functions (ruling R3).
create table app.sessions (
    id                uuid primary key default uuidv7(),
    studio_id         uuid not null references app.studios (id),
    -- The signed-in user; for a preview session, the Admin who started it (ruling R6).
    user_id           uuid not null,
    -- SHA-256 of the cookie value.
    token_hash        bytea not null unique check (octet_length(token_hash) = 32),
    created_at        timestamptz not null default now(),
    expires_at        timestamptz not null,
    last_seen_at      timestamptz not null,
    user_agent        text null,
    -- The user being previewed; null for ordinary sessions.
    preview_target_id uuid null,
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade,
    foreign key (preview_target_id, studio_id) references app.users (id, studio_id) on delete cascade
);
create index sessions_user_idx on app.sessions (user_id);
create index sessions_preview_target_idx on app.sessions (preview_target_id)
    where preview_target_id is not null;

-- Not accessible to xp_app; only via the app.auth_*otp* functions (ruling R3).
create table app.otp_challenges (
    id              uuid primary key default uuidv7(),
    studio_id       uuid not null references app.studios (id),
    identifier      text not null,
    channel         text not null check (channel in ('email', 'whatsapp')),
    -- HMAC-SHA256 of the code under the server secret.
    code_hash       bytea not null,
    -- Hash of the xp_otp_bind cookie of the browser that requested the code.
    browser_binding bytea not null,
    expires_at      timestamptz not null,
    attempts        integer not null default 0 check (attempts >= 0),
    consumed_at     timestamptz null,
    created_at      timestamptz not null default now()
);

-- Not accessible to xp_app; only via app.auth_otp_reserve_send (ruling R3).
create table app.otp_send_log (
    id         bigserial primary key,
    studio_id  uuid not null references app.studios (id),
    identifier text not null,
    ip         inet null,
    sent_at    timestamptz not null,
    created_at timestamptz not null default now()
);
create index otp_send_log_identifier_idx on app.otp_send_log (studio_id, identifier, sent_at);
create index otp_send_log_ip_idx on app.otp_send_log (studio_id, ip, sent_at) where ip is not null;

-- Append-only for xp_app (INSERT and SELECT only). Actor ids are kept as plain values (no
-- foreign key) so the log never blocks, and is never changed by, later changes to users.
create table app.audit_events (
    id            bigserial primary key,
    studio_id     uuid not null references app.studios (id),
    actor_user_id uuid null,
    -- The real Admin behind a preview session (ruling R6).
    preview_of    uuid null,
    action        text not null check (action ~ '^[a-z_]+(\.[a-z_]+)+$'),
    target_type   text not null,
    target_id     uuid null,
    data          jsonb not null default '{}'::jsonb,
    at            timestamptz not null,
    created_at    timestamptz not null default now()
);
create index audit_events_studio_at_idx on app.audit_events (studio_id, at desc);
