-- Forced row-level security, RLS helper functions, the SECURITY DEFINER auth surface and
-- least-privilege grants for the runtime role xp_app.
--
-- Model
-- * The RLS context is the transaction-local setting `app.user_id` (db::tx::with_user).
--   No setting, an unknown user or a deactivated user => no rows anywhere.
-- * Identity tables are visible within the context user's studio; projects and
--   project_members only for app.visible_project_ids(). Finer rules live in domain::can().
-- * FORCE RLS binds the owner too, so xp_migrator (migrations, bootstrap, fixtures, and the
--   SECURITY DEFINER functions below) has an explicit permissive `using (true)` policy on every
--   table (ruling R3). xp_app never gets such a policy.
-- * Everything xp_app does before a user is known goes through narrow SECURITY DEFINER
--   functions (owner xp_migrator, search_path pinned to `app, pg_temp`, all names
--   schema-qualified, EXECUTE revoked from PUBLIC and granted to xp_app only). xp_app has no
--   table privileges at all on sessions, otp_challenges, otp_send_log.
-- * Expiry and rate limits are evaluated against a caller-supplied `p_now` (ruling R8).
-- * Policies call helpers through scalar subselects `(select app.f())` so they run once per
--   statement (an InitPlan), not once per row.

------------------------------------------------------------------------------------------
-- RLS helpers
------------------------------------------------------------------------------------------

-- The RLS context user, or null when unset. After a transaction that set it ends, the
-- setting reads as '' on that connection, which is also treated as "no user".
create function app.current_user_id() returns uuid
language sql stable
as $$
    select nullif(current_setting('app.user_id', true), '')::uuid
$$;

-- The context user's studio; null without a context or for a deactivated user.
-- SECURITY DEFINER because the users policy itself depends on it (no recursion through RLS).
create function app.current_studio_id() returns uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.studio_id
    from app.users u
    where u.id = app.current_user_id()
      and u.status <> 'deactivated'
$$;

-- Projects the context user may see: an active studio user whose studio role has project
-- scope 'all' sees every project of their studio; anyone else sees the projects where they are
-- an active member. SECURITY DEFINER (not INVOKER) because it reads projects and
-- project_members, whose own policies call it: as INVOKER it would recurse through RLS.
-- It depends only on the session's app.user_id, so it reveals nothing beyond the policy.
create function app.visible_project_ids() returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p.id
    from app.users u
    join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
    join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
    join app.projects p on p.studio_id = u.studio_id
    where u.id = app.current_user_id()
      and u.status = 'active'
      and u.side = 'studio'
      and r.project_scope = 'all'
    union
    select pm.project_id
    from app.users u
    join app.project_members pm on pm.user_id = u.id and pm.studio_id = u.studio_id
    where u.id = app.current_user_id()
      and u.status = 'active'
      and pm.status = 'active'
$$;

------------------------------------------------------------------------------------------
-- Auth bootstrap (no user known yet)
------------------------------------------------------------------------------------------

-- The only studio (ruling R7). Raises unless exactly one studio exists.
create function app.auth_single_studio_id() returns uuid
language plpgsql stable security definer
set search_path = app, pg_temp
as $$
declare
    v_ids uuid[];
begin
    select array_agg(s.id) into v_ids from app.studios s;
    if coalesce(cardinality(v_ids), 0) <> 1 then
        raise exception 'expected exactly one studio, found %', coalesce(cardinality(v_ids), 0)
            using errcode = 'P0001';
    end if;
    return v_ids[1];
end
$$;

-- Users of the studio whose email or phone equals the (already normalised) identifier.
-- Returns staff too; the caller decides who may receive a code.
create function app.auth_find_user_by_identifier(p_studio uuid, p_ident text)
returns table (user_id uuid, side text, status text, is_freelancer boolean, access_ends_on date)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.id, u.side, u.status, coalesce(m.is_freelancer, false), m.access_ends_on
    from app.users u
    left join app.studio_memberships m on m.user_id = u.id
    where u.studio_id = p_studio
      -- Explicit citext operator: with public off the search_path, a bare `=` would resolve
      -- to text = text (case-sensitive) through citext's implicit cast to text.
      and (u.email operator(public.=) p_ident::public.citext or u.phone = p_ident)
$$;

-- The studio user bound to a Google `sub`.
create function app.auth_find_user_by_google_sub(p_studio uuid, p_google_sub text)
returns table (user_id uuid, side text, status text, is_freelancer boolean, access_ends_on date)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.id, u.side, u.status, coalesce(m.is_freelancer, false), m.access_ends_on
    from app.users u
    left join app.studio_memberships m on m.user_id = u.id
    where u.studio_id = p_studio
      and u.google_sub = p_google_sub
$$;

-- Bind a Google `sub` to a non-deactivated, non-freelancer studio user that has none yet.
-- Never overwrites. Returns whether it bound.
create function app.auth_bind_google_sub(p_user_id uuid, p_google_sub text) returns boolean
language sql volatile security definer
set search_path = app, pg_temp
as $$
    with bound as (
        update app.users u
        set google_sub = p_google_sub
        where u.id = p_user_id
          and u.side = 'studio'
          and u.google_sub is null
          and u.status <> 'deactivated'
          and not exists (select 1 from app.studio_memberships m
                          where m.user_id = u.id and m.is_freelancer)
        returning 1
    )
    select exists (select 1 from bound)
$$;

-- Pending (not accepted, not revoked, not expired at p_now) invitations for the identifier
-- (ruling R4: matched only by studio + normalised identifier, never by a token).
create function app.auth_find_pending_invitation(p_studio uuid, p_ident text, p_now timestamptz)
returns table (invitation_id uuid, side text, user_id uuid, role_id uuid, project_id uuid,
               expires_at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select i.id, i.side, i.user_id, i.role_id, i.project_id, i.expires_at
    from app.invitations i
    where i.studio_id = p_studio
      and i.identifier = p_ident
      and i.accepted_at is null
      and i.revoked_at is null
      and i.expires_at > p_now
    order by i.created_at, i.id
$$;

-- Accept a pending invitation at p_now: marks it accepted, activates an invited user and, for
-- a project invitation, makes the membership exactly what the invitation says (active, with
-- the invitation's role). Returns false (changing nothing) if the invitation is not pending at
-- p_now or the invitee is deactivated. Call only after the invitee proved the identifier.
create function app.auth_accept_invitation(p_invitation_id uuid, p_now timestamptz)
returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v app.invitations%rowtype;
begin
    select * into v
    from app.invitations i
    where i.id = p_invitation_id
      and i.accepted_at is null
      and i.revoked_at is null
      and i.expires_at > p_now
    for update;
    if not found then
        return false;
    end if;
    if not exists (select 1 from app.users u
                   where u.id = v.user_id and u.status <> 'deactivated') then
        return false;
    end if;

    update app.invitations i set accepted_at = p_now where i.id = v.id;
    update app.users u set status = 'active' where u.id = v.user_id and u.status = 'invited';
    if v.project_id is not null then
        insert into app.project_members as pm (project_id, user_id, studio_id, role_id, status)
        values (v.project_id, v.user_id, v.studio_id, v.role_id, 'active')
        on conflict (project_id, user_id)
        do update set status = 'active', role_id = excluded.role_id;
    end if;
    return true;
end
$$;

-- Atomically check the send limits at p_now and, if within them, record a send.
-- Returns whether the caller may send a code. Refused requests are not recorded.
-- p_ip null skips the per-IP limit.
create function app.auth_otp_reserve_send(
    p_studio uuid, p_identifier text, p_ip inet, p_now timestamptz,
    p_identifier_window interval, p_identifier_max integer,
    p_ip_window interval, p_ip_max integer
) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
begin
    -- Serialise concurrent reservations for the same identifier / IP (lock order: identifier,
    -- then IP, everywhere) so the counts cannot be raced past the limits.
    perform pg_advisory_xact_lock(
        hashtextextended('xp_otp_identifier:' || p_studio::text || ':' || p_identifier, 0));
    if p_ip is not null then
        perform pg_advisory_xact_lock(
            hashtextextended('xp_otp_ip:' || p_studio::text || ':' || host(p_ip), 0));
    end if;

    if (select count(*) from app.otp_send_log l
        where l.studio_id = p_studio
          and l.identifier = p_identifier
          and l.sent_at > p_now - p_identifier_window) >= p_identifier_max then
        return false;
    end if;
    if p_ip is not null and
       (select count(*) from app.otp_send_log l
        where l.studio_id = p_studio
          and l.ip = p_ip
          and l.sent_at > p_now - p_ip_window) >= p_ip_max then
        return false;
    end if;

    insert into app.otp_send_log (studio_id, identifier, ip, sent_at)
    values (p_studio, p_identifier, p_ip, p_now);
    return true;
end
$$;

-- Store a new challenge; returns its id.
create function app.auth_create_otp_challenge(
    p_studio uuid, p_identifier text, p_channel text, p_code_hash bytea,
    p_browser_binding bytea, p_expires_at timestamptz
) returns uuid
language sql volatile security definer
set search_path = app, pg_temp
as $$
    insert into app.otp_challenges (studio_id, identifier, channel, code_hash, browser_binding,
                                    expires_at)
    values (p_studio, p_identifier, p_channel, p_code_hash, p_browser_binding, p_expires_at)
    returning id
$$;

-- One verification attempt at p_now. Returns the challenge's (studio, identifier, channel) and
-- consumes it when the code and the browser binding both match and it has not expired;
-- otherwise returns no row. Every attempt on a live challenge counts; the attempt that reaches
-- p_max_attempts without success consumes (burns) it. Unknown, consumed and expired challenges
-- return no row and change nothing. Do not call inside a transaction that is rolled back on
-- failure, or the attempt count is lost.
create function app.auth_verify_otp(
    p_challenge_id uuid, p_code_hash bytea, p_browser_binding bytea, p_now timestamptz,
    p_max_attempts integer
) returns table (studio_id uuid, identifier text, channel text)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
#variable_conflict use_column
declare
    v app.otp_challenges%rowtype;
    v_attempts integer;
begin
    select * into v
    from app.otp_challenges c
    where c.id = p_challenge_id
      and c.consumed_at is null
    for update;
    if not found or v.expires_at <= p_now then
        return;
    end if;

    v_attempts := v.attempts + 1;
    if v.code_hash = p_code_hash and v.browser_binding = p_browser_binding then
        update app.otp_challenges c
        set attempts = v_attempts, consumed_at = p_now
        where c.id = v.id;
        return query select v.studio_id, v.identifier, v.channel;
        return;
    end if;

    update app.otp_challenges c
    set attempts = v_attempts,
        consumed_at = case when v_attempts >= p_max_attempts then p_now end
    where c.id = v.id;
end
$$;

-- Create a session for an active user (raises otherwise); returns its id. For a preview
-- session p_user_id is the Admin and p_preview_target_id the previewed user (ruling R6).
create function app.auth_create_session(
    p_studio uuid, p_user_id uuid, p_token_hash bytea, p_now timestamptz,
    p_expires_at timestamptz, p_user_agent text, p_preview_target_id uuid
) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
begin
    if not exists (select 1 from app.users u
                   where u.id = p_user_id and u.studio_id = p_studio and u.status = 'active') then
        raise exception 'session owner is not an active user of the studio'
            using errcode = 'P0001';
    end if;
    insert into app.sessions (studio_id, user_id, token_hash, expires_at, last_seen_at,
                              user_agent, preview_target_id)
    values (p_studio, p_user_id, p_token_hash, p_expires_at, p_now, p_user_agent,
            p_preview_target_id)
    returning id into v_id;
    update app.users u
    set last_active_at = greatest(u.last_active_at, p_now)
    where u.id = p_user_id;
    return v_id;
end
$$;

-- The unexpired (at p_now) session with this token hash, if any.
create function app.auth_find_session(p_token_hash bytea, p_now timestamptz)
returns table (session_id uuid, studio_id uuid, user_id uuid, preview_target_id uuid,
               expires_at timestamptz, last_seen_at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select s.id, s.studio_id, s.user_id, s.preview_target_id, s.expires_at, s.last_seen_at
    from app.sessions s
    where s.token_hash = p_token_hash
      and s.expires_at > p_now
$$;

-- Move last_seen_at (and the owner's users.last_active_at) forward to p_now; never backwards.
-- Throttling (at most every 5 minutes) is the caller's decision.
create function app.auth_touch_session(p_session_id uuid, p_now timestamptz) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid;
begin
    update app.sessions s
    set last_seen_at = p_now
    where s.id = p_session_id
      and s.last_seen_at < p_now
    returning s.user_id into v_user;
    if found then
        update app.users u
        set last_active_at = greatest(u.last_active_at, p_now)
        where u.id = v_user;
    end if;
end
$$;

-- Delete the session with this token hash (sign-out, preview exit). Returns whether one existed.
create function app.auth_delete_session(p_token_hash bytea) returns boolean
language sql volatile security definer
set search_path = app, pg_temp
as $$
    with gone as (
        delete from app.sessions s where s.token_hash = p_token_hash returning 1
    )
    select exists (select 1 from gone)
$$;

------------------------------------------------------------------------------------------
-- Context-bound session maintenance (a user is known: requires app.user_id)
------------------------------------------------------------------------------------------

-- Delete every session of p_user_id, and every preview of them, within the context user's
-- studio (used by deactivation). Without a context, or across studios, deletes nothing.
-- The capability check (users.manage) is the caller's.
create function app.revoke_user_sessions(p_user_id uuid) returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
    v_count integer;
begin
    if v_studio is null then
        return 0;
    end if;
    delete from app.sessions s
    where (s.user_id = p_user_id or s.preview_target_id = p_user_id)
      and s.studio_id = v_studio;
    get diagnostics v_count = row_count;
    return v_count;
end
$$;

------------------------------------------------------------------------------------------
-- Function privileges: nothing for PUBLIC, EXECUTE for xp_app
------------------------------------------------------------------------------------------

revoke all on function app.current_user_id() from public;
revoke all on function app.current_studio_id() from public;
revoke all on function app.visible_project_ids() from public;
revoke all on function app.auth_single_studio_id() from public;
revoke all on function app.auth_find_user_by_identifier(uuid, text) from public;
revoke all on function app.auth_find_user_by_google_sub(uuid, text) from public;
revoke all on function app.auth_bind_google_sub(uuid, text) from public;
revoke all on function app.auth_find_pending_invitation(uuid, text, timestamptz) from public;
revoke all on function app.auth_accept_invitation(uuid, timestamptz) from public;
revoke all on function app.auth_otp_reserve_send(uuid, text, inet, timestamptz, interval, integer, interval, integer) from public;
revoke all on function app.auth_create_otp_challenge(uuid, text, text, bytea, bytea, timestamptz) from public;
revoke all on function app.auth_verify_otp(uuid, bytea, bytea, timestamptz, integer) from public;
revoke all on function app.auth_create_session(uuid, uuid, bytea, timestamptz, timestamptz, text, uuid) from public;
revoke all on function app.auth_find_session(bytea, timestamptz) from public;
revoke all on function app.auth_touch_session(uuid, timestamptz) from public;
revoke all on function app.auth_delete_session(bytea) from public;
revoke all on function app.revoke_user_sessions(uuid) from public;

grant execute on function app.current_user_id() to xp_app;
grant execute on function app.current_studio_id() to xp_app;
grant execute on function app.visible_project_ids() to xp_app;
grant execute on function app.auth_single_studio_id() to xp_app;
grant execute on function app.auth_find_user_by_identifier(uuid, text) to xp_app;
grant execute on function app.auth_find_user_by_google_sub(uuid, text) to xp_app;
grant execute on function app.auth_bind_google_sub(uuid, text) to xp_app;
grant execute on function app.auth_find_pending_invitation(uuid, text, timestamptz) to xp_app;
grant execute on function app.auth_accept_invitation(uuid, timestamptz) to xp_app;
grant execute on function app.auth_otp_reserve_send(uuid, text, inet, timestamptz, interval, integer, interval, integer) to xp_app;
grant execute on function app.auth_create_otp_challenge(uuid, text, text, bytea, bytea, timestamptz) to xp_app;
grant execute on function app.auth_verify_otp(uuid, bytea, bytea, timestamptz, integer) to xp_app;
grant execute on function app.auth_create_session(uuid, uuid, bytea, timestamptz, timestamptz, text, uuid) to xp_app;
grant execute on function app.auth_find_session(bytea, timestamptz) to xp_app;
grant execute on function app.auth_touch_session(uuid, timestamptz) to xp_app;
grant execute on function app.auth_delete_session(bytea) to xp_app;
grant execute on function app.revoke_user_sessions(uuid) to xp_app;

------------------------------------------------------------------------------------------
-- Row-level security: ENABLE + FORCE everywhere, owner policy everywhere
------------------------------------------------------------------------------------------

alter table app.studios            enable row level security;
alter table app.users              enable row level security;
alter table app.client_companies   enable row level security;
alter table app.client_users       enable row level security;
alter table app.roles              enable row level security;
alter table app.role_capabilities  enable row level security;
alter table app.studio_memberships enable row level security;
alter table app.projects           enable row level security;
alter table app.project_members    enable row level security;
alter table app.invitations        enable row level security;
alter table app.sessions           enable row level security;
alter table app.otp_challenges     enable row level security;
alter table app.otp_send_log       enable row level security;
alter table app.audit_events       enable row level security;

alter table app.studios            force row level security;
alter table app.users              force row level security;
alter table app.client_companies   force row level security;
alter table app.client_users       force row level security;
alter table app.roles              force row level security;
alter table app.role_capabilities  force row level security;
alter table app.studio_memberships force row level security;
alter table app.projects           force row level security;
alter table app.project_members    force row level security;
alter table app.invitations        force row level security;
alter table app.sessions           force row level security;
alter table app.otp_challenges     force row level security;
alter table app.otp_send_log       force row level security;
alter table app.audit_events       force row level security;

create policy owner_all on app.studios            as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.users              as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.client_companies   as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.client_users       as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.roles              as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.role_capabilities  as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.studio_memberships as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.projects           as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.project_members    as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.invitations        as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sessions           as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.otp_challenges     as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.otp_send_log       as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.audit_events       as permissive for all to xp_migrator using (true) with check (true);

-- xp_app: the studio row of the context user.
create policy app_studio on app.studios as permissive for all to xp_app
    using (id = (select app.current_studio_id()))
    with check (id = (select app.current_studio_id()));

-- xp_app: identity tables, within the context user's studio.
create policy app_studio on app.users as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id()))
    with check (studio_id = (select app.current_studio_id()));
create policy app_studio on app.client_companies as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id()))
    with check (studio_id = (select app.current_studio_id()));
create policy app_studio on app.client_users as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id()))
    with check (studio_id = (select app.current_studio_id()));
create policy app_studio on app.roles as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id()))
    with check (studio_id = (select app.current_studio_id()));
create policy app_studio on app.role_capabilities as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id()))
    with check (studio_id = (select app.current_studio_id()));
create policy app_studio on app.studio_memberships as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id()))
    with check (studio_id = (select app.current_studio_id()));
create policy app_studio on app.invitations as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id()))
    with check (studio_id = (select app.current_studio_id()));
create policy app_studio on app.audit_events as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id()))
    with check (studio_id = (select app.current_studio_id()));

-- xp_app: projects and their members, only for visible projects (membership backstop).
create policy app_visible on app.projects as permissive for all to xp_app
    using (id in (select app.visible_project_ids()))
    with check (id in (select app.visible_project_ids()));
create policy app_visible on app.project_members as permissive for all to xp_app
    using (project_id in (select app.visible_project_ids()))
    with check (project_id in (select app.visible_project_ids()));

-- sessions, otp_challenges, otp_send_log: no xp_app policy and no xp_app privileges.

------------------------------------------------------------------------------------------
-- Table privileges for xp_app (exactly what Plan 1 needs; later migrations add more)
------------------------------------------------------------------------------------------

grant usage on schema app to xp_app;

grant select on app.studios to xp_app;

-- google_sub (auth_bind_google_sub) and last_active_at (session functions) are definer-only.
grant select on app.users to xp_app;
grant insert (id, studio_id, side, display_name, email, phone, status) on app.users to xp_app;
grant update (display_name, email, phone, status, deactivated_at) on app.users to xp_app;

grant select on app.client_companies to xp_app;

grant select, insert on app.client_users to xp_app;

-- Built-in roles are seeded by the owner (bootstrap); xp_app cannot mark a role built-in.
grant select, delete on app.roles to xp_app;
grant insert (id, studio_id, side, name, project_scope) on app.roles to xp_app;
grant update (name, project_scope) on app.roles to xp_app;

grant select, insert, delete on app.role_capabilities to xp_app;

grant select, insert on app.studio_memberships to xp_app;
grant update (role_id, is_freelancer, access_ends_on) on app.studio_memberships to xp_app;

grant select on app.projects to xp_app;

grant select, insert on app.project_members to xp_app;
grant update (role_id, status) on app.project_members to xp_app;

-- accepted_at is set only by auth_accept_invitation.
grant select on app.invitations to xp_app;
grant insert (id, studio_id, side, identifier, user_id, role_id, project_id, invited_by, expires_at)
    on app.invitations to xp_app;
grant update (expires_at, revoked_at) on app.invitations to xp_app;

-- Append-only: INSERT and SELECT, never UPDATE / DELETE / TRUNCATE.
grant select on app.audit_events to xp_app;
grant insert (studio_id, actor_user_id, preview_of, action, target_type, target_id, data, at)
    on app.audit_events to xp_app;
grant usage on sequence app.audit_events_id_seq to xp_app;
