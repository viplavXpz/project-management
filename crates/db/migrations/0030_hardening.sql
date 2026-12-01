-- Plan 8 (hardening, audit and launch). One migration; each slice appends its own section,
-- headed `-- H<n>: ...`. Nothing here references objects of Plans 6 and 7 (0026-0029).

------------------------------------------------------------------------------------------
-- H2: the audit viewer
--
-- `audit_events.project_id` is derived by a before-insert trigger from the entry itself, so no
-- `db::audit::record` call site changes: first `data.project_id` / `data.project` (when that is
-- a project of the same studio), else the target, through a fixed map of target type to table.
-- Target types that name no project (users, roles, invitations, ...) stay null: studio level.
-- A source scan (`audit_target_types_are_mapped`) keeps the two lists complete.
------------------------------------------------------------------------------------------

alter table app.audit_events add column project_id uuid null;

create function app.audit_project_of(p_studio uuid, p_type text, p_id uuid, p_data jsonb)
returns uuid
language plpgsql
stable
security definer
set search_path = app, pg_temp
as $$
declare
    cand text := coalesce(p_data ->> 'project_id', p_data ->> 'project');
    found uuid;
begin
    if cand ~* '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$' then
        select id into found from app.projects where id = cand::uuid and studio_id = p_studio;
        if found is not null then
            return found;
        end if;
    end if;
    if p_id is null then
        return null;
    end if;
    case p_type
        when 'project' then
            select id into found from app.projects where id = p_id and studio_id = p_studio;
        when 'milestone' then
            select project_id into found from app.milestones where id = p_id and studio_id = p_studio;
        when 'task' then
            select project_id into found from app.tasks where id = p_id and studio_id = p_studio;
        when 'version' then
            select project_id into found from app.versions where id = p_id and studio_id = p_studio;
        when 'file' then
            select project_id into found from app.files where id = p_id and studio_id = p_studio;
        when 'slot' then
            select project_id into found from app.slots where id = p_id and studio_id = p_studio;
        when 'date_change_request' then
            select project_id into found from app.date_change_requests where id = p_id and studio_id = p_studio;
        when 'plan_snapshot' then
            select project_id into found from app.plan_snapshots where id = p_id and studio_id = p_studio;
        when 'round' then
            select project_id into found from app.rounds where id = p_id and studio_id = p_studio;
        when 'approval' then
            select project_id into found from app.approvals where id = p_id and studio_id = p_studio;
        when 'approval_request' then
            select project_id into found from app.approval_requests where id = p_id and studio_id = p_studio;
        when 'comment' then
            select project_id into found from app.comments where id = p_id and studio_id = p_studio;
        when 'conflict_flag' then
            select project_id into found from app.conflict_flags where id = p_id and studio_id = p_studio;
        when 'delay_flag' then
            select project_id into found from app.client_delay_flags where id = p_id and studio_id = p_studio;
        when 'studio_note' then
            select project_id into found from app.studio_notes where id = p_id and studio_id = p_studio;
        when 'on_behalf_record' then
            select project_id into found from app.on_behalf_records where id = p_id and studio_id = p_studio;
        else
            found := null;
    end case;
    return found;
end;
$$;
revoke all on function app.audit_project_of(uuid, text, uuid, jsonb) from public;

create function app.audit_derive_project()
returns trigger
language plpgsql
security definer
set search_path = app, pg_temp
as $$
begin
    if new.project_id is null then
        new.project_id := app.audit_project_of(new.studio_id, new.target_type, new.target_id, new.data);
    end if;
    return new;
end;
$$;
revoke all on function app.audit_derive_project() from public;

create trigger audit_events_project
    before insert on app.audit_events
    for each row execute function app.audit_derive_project();

-- Backfill (as the owner: the log is append-only for xp_app only). Besides the trigger's own
-- rule, two kinds of entries written before `data.project` was added to them (gate C-6):
-- * a milestone reorder, whose target is the project itself (type `milestone`);
-- * an entry about a milestone deleted since (`milestone.deleted` and the milestone's earlier
--   entries): the project of any other entry about the same milestone.
create function app.audit_backfill_projects() returns bigint
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_n bigint;
    v_more bigint;
begin
    update app.audit_events
       set project_id = app.audit_project_of(studio_id, target_type, target_id, data)
     where project_id is null;
    get diagnostics v_n = row_count;
    update app.audit_events a
       set project_id = p.id
      from app.projects p
     where a.project_id is null and a.target_type = 'milestone'
       and p.id = a.target_id and p.studio_id = a.studio_id;
    get diagnostics v_more = row_count;
    v_n := v_n + v_more;
    update app.audit_events a
       set project_id = k.project_id
      from (select distinct on (e.studio_id, e.target_id) e.studio_id, e.target_id, e.project_id
              from app.audit_events e
             where e.target_type = 'milestone' and e.target_id is not null
               and e.project_id is not null
             order by e.studio_id, e.target_id, e.at, e.id) k
     where a.project_id is null and a.target_type = 'milestone'
       and k.studio_id = a.studio_id and k.target_id = a.target_id;
    get diagnostics v_more = row_count;
    return v_n + v_more;
end;
$$;
revoke all on function app.audit_backfill_projects() from public;
select app.audit_backfill_projects();

create index audit_events_project_at_idx
    on app.audit_events (studio_id, project_id, at desc, id desc) where project_id is not null;
create index audit_events_on_behalf_at_idx
    on app.audit_events (studio_id, at desc, id desc) where data ? 'on_behalf';
create index audit_events_actor_at_idx
    on app.audit_events (studio_id, actor_user_id, at desc, id desc);
create index audit_events_studio_at_id_idx
    on app.audit_events (studio_id, at desc, id desc);

------------------------------------------------------------------------------------------
-- H5: personal data (export, erasure as anonymisation, note redaction, re-apply after a
--     restore) and an Admin's deletion and restore of an archived project's media.
------------------------------------------------------------------------------------------
--
-- Erasure (D12, owner answer Q2) anonymises: the name becomes "Former client member" /
-- "Former studio member", email, phone and the Google binding are removed, the person's sign-in
-- state (sessions, codes, send logs, invitations addressed to them) is deleted, the history's
-- copies of their name are rewritten and contact values in audit data become "[erased]".
-- Comments, decisions and history stay. Agreement notes the Admin picks are replaced by
-- "[Removed at the person's request on 2 Dec 2026]" in the record and in every copy (audit,
-- history facts).
--
-- Redaction is the only hole in the append-only records (D13), and a narrow one:
-- * the writes happen only inside owner-owned SECURITY DEFINER functions (current_user is
--   xp_migrator there, so app.guard_append_only lets them through), with search_path pinned;
-- * each callable function re-checks that the context is an active studio user holding
--   `users.manage` (app.current_user_has_studio_cap); clients, artists and Leads get
--   `insufficient_privilege`;
-- * the replacement text is computed inside from the instant (never passed in), and only the
--   `note` column and the listed JSON paths change;
-- * a note may be redacted only on a project of the erased person (their membership in any
--   status, or a record they made themselves).
--
-- Every erasure and redaction is logged in app.privacy_requests without names or contacts, so
-- app.privacy_reapply() (owner only; deploy/backup/restore.sh runs it) replays them after a
-- restore brings the old values back.
--
-- Media (D15, owner answer "retention"): app.media_delete_project soft-deletes every live file
-- of an ARCHIVED project in one batch (app.media_batch); the normal 30-day purge then queues
-- the objects (B2 keeps hidden versions 30 days more). app.media_restore_project undoes the
-- newest batch while none of its files has been queued for purge.

-- Erased people have no contact at all: the "email or phone" rule allows that only for them,
-- and an erased person can never be active again.
alter table app.users add column erased_at timestamptz null;
do $$
declare
    v_name text;
begin
    select conname into v_name
    from pg_constraint
    where conrelid = 'app.users'::regclass and contype = 'c'
      and pg_get_constraintdef(oid) ilike '%email IS NOT NULL%OR%phone IS NOT NULL%';
    if v_name is null then
        raise exception 'users contact check not found';
    end if;
    execute format('alter table app.users drop constraint %I', v_name);
end
$$;
alter table app.users
    add constraint users_contact_check
        check (email is not null or phone is not null or erased_at is not null),
    add constraint users_erased_deactivated_check
        check (erased_at is null or status = 'deactivated');

-- The ledger. No names, no contacts: ids, kind, instants and the Admin's reason (the API
-- refuses a reason that contains the person's name, email or phone).
create table app.privacy_requests (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    kind         text not null check (kind in ('export', 'erasure', 'note_redaction')),
    subject_user uuid null,
    record_ids   uuid[] not null default '{}',
    at           timestamptz not null,
    by_user      uuid not null,
    reason       text not null check (char_length(btrim(reason)) between 1 and 300),
    created_at   timestamptz not null default now(),
    check (kind <> 'erasure' or subject_user is not null),
    check (kind <> 'note_redaction' or cardinality(record_ids) = 1)
);
create index privacy_requests_studio_at_idx on app.privacy_requests (studio_id, at);

alter table app.privacy_requests enable row level security;
alter table app.privacy_requests force row level security;
create policy owner_all on app.privacy_requests as permissive for all to xp_migrator
    using (true) with check (true);
create trigger privacy_requests_append_only before update or delete on app.privacy_requests
    for each row execute function app.guard_append_only();

-- Whether the context user is an active studio user whose role holds `p_cap` (a freelancer
-- only until their access end, IST). SECURITY DEFINER: reads memberships and role
-- capabilities whatever the caller's view.
create function app.current_user_has_studio_cap(p_cap text) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1
        from app.users u
        join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
        join app.role_capabilities rc on rc.role_id = m.role_id and rc.studio_id = m.studio_id
        where u.id = app.current_user_id()
          and u.status = 'active'
          and u.side = 'studio'
          and rc.cap_key = p_cap
          and (not m.is_freelancer
               or m.access_ends_on >= (now() at time zone 'Asia/Kolkata')::date)
    )
$$;

create policy app_select on app.privacy_requests as permissive for select to xp_app
    using (studio_id = (select app.current_studio_id())
           and (select app.current_user_has_studio_cap('users.manage')));
grant select on app.privacy_requests to xp_app;

-- The fixed redaction text for an instant (the IST day): never chosen by a caller.
create function app.privacy_redaction_text(p_at timestamptz) returns text
language sql immutable
set search_path = app, pg_temp
as $$
    select '[Removed at the person''s request on '
           || to_char(p_at at time zone 'Asia/Kolkata', 'FMDD Mon YYYY') || ']'
$$;

-- `p` with every string under a contact key (email, phone, identifier, to) equal to one of
-- `p_contacts` (lower case) replaced by "[erased]", and every string under a name key
-- (display_name, actor_name) equal to one of `p_names` replaced by `p_anon`, at any depth.
create function app.privacy_scrub(p jsonb, p_contacts text[], p_names text[], p_anon text)
returns jsonb
language plpgsql immutable
set search_path = app, pg_temp
as $$
declare
    v_key text;
    v_val jsonb;
    v_out jsonb;
begin
    if jsonb_typeof(p) = 'object' then
        v_out := '{}'::jsonb;
        for v_key, v_val in select key, value from jsonb_each(p) loop
            if jsonb_typeof(v_val) = 'string'
               and v_key in ('email', 'phone', 'identifier', 'to')
               and lower(v_val #>> '{}') = any(p_contacts) then
                v_out := v_out || jsonb_build_object(v_key, '[erased]');
            elsif jsonb_typeof(v_val) = 'string'
               and v_key in ('display_name', 'actor_name')
               and (v_val #>> '{}') = any(p_names) then
                v_out := v_out || jsonb_build_object(v_key, p_anon);
            else
                v_out := v_out || jsonb_build_object(v_key,
                                                     app.privacy_scrub(v_val, p_contacts, p_names, p_anon));
            end if;
        end loop;
        return v_out;
    elsif jsonb_typeof(p) = 'array' then
        select coalesce(jsonb_agg(app.privacy_scrub(e, p_contacts, p_names, p_anon) order by n), '[]'::jsonb)
        into v_out
        from jsonb_array_elements(p) with ordinality as a(e, n);
        return v_out;
    end if;
    return p;
end
$$;

-- The data side of an erasure, idempotent (also run by app.privacy_reapply). Not callable by
-- xp_app: the checked entry point is app.privacy_erase_user.
create function app.privacy_erase_core(p_user uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid;
    v_side text;
    v_name text;
    v_email text;
    v_phone text;
    v_anon text;
    v_contacts text[];
begin
    select u.studio_id, u.side, u.display_name, u.email::text, u.phone
    into v_studio, v_side, v_name, v_email, v_phone
    from app.users u where u.id = p_user
    for update;
    if not found then
        return false;
    end if;
    v_anon := case when v_side = 'client' then 'Former client member' else 'Former studio member' end;
    v_contacts := array_remove(array[lower(v_email), lower(v_phone)], null);

    -- Sign-in state: sessions (and previews of them), codes and send logs by identifier,
    -- invitation throttling by identifier, invitations addressed to them (their delivery rows
    -- go with them).
    delete from app.sessions s
    where s.studio_id = v_studio and (s.user_id = p_user or s.preview_target_id = p_user);
    if cardinality(v_contacts) > 0 then
        delete from app.otp_challenges c
        where c.studio_id = v_studio and lower(c.identifier) = any(v_contacts);
        delete from app.otp_send_log l
        where l.studio_id = v_studio and lower(l.identifier) = any(v_contacts);
        delete from app.invite_throttle_log t
        where t.studio_id = v_studio and t.kind = 'delivery' and lower(t.subject) = any(v_contacts);
    end if;
    delete from app.invitations i where i.studio_id = v_studio and i.user_id = p_user;

    -- Copies of the name in the history, and contact values (and, on rows about them, the
    -- name) in audit data.
    update app.project_history h
    set facts = jsonb_set(h.facts, '{actor_name}', to_jsonb(v_anon))
    where h.studio_id = v_studio and h.actor_id = p_user
      and h.facts ? 'actor_name' and h.facts ->> 'actor_name' is distinct from v_anon;
    if cardinality(v_contacts) > 0 then
        update app.audit_events a
        set data = app.privacy_scrub(a.data, v_contacts, array[]::text[], v_anon)
        where a.studio_id = v_studio
          and exists (select 1 from unnest(v_contacts) c
                      where strpos(lower(a.data::text), c) > 0);
    end if;
    if v_name is distinct from v_anon then
        update app.audit_events a
        set data = app.privacy_scrub(a.data, array[]::text[], array[v_name], v_anon)
        where a.studio_id = v_studio
          and (a.target_id = p_user or a.actor_user_id = p_user)
          and strpos(a.data::text, v_name) > 0;
    end if;

    -- Live decision-history exports of their projects still carry their name (gate S-4): gone,
    -- objects queued for collection now.
    perform app.privacy_drop_exports(v_studio, array(
        select pm.project_id from app.project_members pm where pm.user_id = p_user
        union select r.project_id from app.on_behalf_records r
              where r.studio_id = v_studio and r.recorded_by = p_user
        union select h.project_id from app.project_history h
              where h.studio_id = v_studio and h.actor_id = p_user), p_at);

    -- The person: anonymous, no contact, no Google binding, deactivated for good.
    update app.users u
    set display_name = v_anon,
        email = null,
        phone = null,
        google_sub = null,
        status = 'deactivated',
        deactivated_at = coalesce(u.deactivated_at, p_at),
        erased_at = coalesce(u.erased_at, p_at)
    where u.id = p_user;
    return true;
end
$$;

-- Delete the live decision-history exports (app.decision_exports, H3) of `p_projects` and queue
-- both of their objects for collection at `p_at` (gate S-4): an export made before an erasure
-- or a redaction still holds the old name or note. The bucket keeps hidden versions for its
-- lifecycle window (docs/operations/personal-data.md). Idempotent. Not callable by xp_app.
create function app.privacy_drop_exports(p_studio uuid, p_projects uuid[], p_at timestamptz)
returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_n integer;
begin
    with gone as (
        delete from app.decision_exports e
        where e.studio_id = p_studio and e.project_id = any(p_projects)
        returning e.studio_id, e.id
    ), keys as (
        insert into app.gc_queue as q (object_key, studio_id, reason, not_before)
        select k.key, g.studio_id, 'privacy', p_at
        from gone g
        cross join lateral (values
            ('exports/' || g.studio_id || '/' || g.id || '/source.html'),
            ('exports/' || g.studio_id || '/' || g.id || '/export.pdf')) as k (key)
        on conflict (object_key) do update set not_before = least(q.not_before, excluded.not_before)
        returning 1
    )
    -- (A data-modifying CTE runs to completion whether or not it is read.)
    select count(*) into v_n from gone;
    return v_n;
end
$$;

-- The data side of a note redaction, idempotent. Not callable by xp_app.
create function app.privacy_redact_core(p_record uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_text text := app.privacy_redaction_text(p_at);
    v_studio uuid;
    v_project uuid;
begin
    select r.studio_id, r.project_id into v_studio, v_project
    from app.on_behalf_records r where r.id = p_record;
    if not found then
        return false;
    end if;
    perform app.privacy_drop_exports(v_studio, array[v_project], p_at);
    update app.on_behalf_records r set note = v_text
    where r.id = p_record and r.note is distinct from v_text;
    update app.audit_events a
    set data = jsonb_set(a.data, '{on_behalf,note}', to_jsonb(v_text))
    where a.studio_id = v_studio
      and a.data -> 'on_behalf' ->> 'id' = p_record::text
      and a.data -> 'on_behalf' ? 'note'
      and a.data -> 'on_behalf' ->> 'note' is distinct from v_text;
    update app.project_history h
    set facts = jsonb_set(h.facts, '{note}', to_jsonb(v_text))
    where h.studio_id = v_studio and h.on_behalf_id = p_record
      and h.facts ? 'note' and h.facts ->> 'note' is distinct from v_text;
    return true;
end
$$;

-- Whether `p_record` is a note on a project of `p_user` (any membership, or recorded by them).
create function app.privacy_note_is_theirs(p_record uuid, p_user uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1 from app.on_behalf_records r
        where r.id = p_record
          and r.studio_id = app.current_studio_id()
          and (r.recorded_by = p_user
               or exists (select 1 from app.project_members pm
                          where pm.project_id = r.project_id and pm.user_id = p_user))
    )
$$;

-- Erase `p_user` and redact the notes `p_redact` (each on one of their projects), at `p_at`,
-- for `p_reason`; logs one `erasure` row. The caller (db::privacy::erase) has already refused
-- self, the last Admin and a mismatched confirmation, and deactivated the person (audited).
-- Raises insufficient_privilege for anyone but an active studio user with users.manage, for a
-- person outside the caller's studio, and for a note not on the person's projects.
create function app.privacy_erase_user(p_user uuid, p_at timestamptz, p_reason text,
                                       p_redact uuid[])
returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
    v_by uuid := app.current_user_id();
    v_record uuid;
    v_redacted integer := 0;
begin
    if v_studio is null or not app.current_user_has_studio_cap('users.manage') then
        raise exception 'privacy erasure needs users.manage' using errcode = '42501';
    end if;
    if p_user = v_by then
        raise exception 'cannot erase oneself' using errcode = '42501';
    end if;
    if not exists (select 1 from app.users u where u.id = p_user and u.studio_id = v_studio) then
        raise exception 'no such person' using errcode = '42501';
    end if;
    foreach v_record in array coalesce(p_redact, '{}') loop
        if not exists (select 1 from app.on_behalf_records r
                       where r.id = v_record and r.studio_id = v_studio)
           or not app.privacy_note_is_theirs(v_record, p_user) then
            raise exception 'note not on their projects' using errcode = '42501';
        end if;
    end loop;
    perform app.privacy_erase_core(p_user, p_at);
    foreach v_record in array coalesce(p_redact, '{}') loop
        perform app.privacy_redact_core(v_record, p_at);
        v_redacted := v_redacted + 1;
    end loop;
    insert into app.privacy_requests (studio_id, kind, subject_user, record_ids, at, by_user, reason)
    values (v_studio, 'erasure', p_user, coalesce(p_redact, '{}'), p_at, v_by, p_reason);
    return v_redacted;
end
$$;

-- Redact one note on its own, for `p_user` (a person's request without an erasure, or a note
-- found after their erasure; gate C-12), logged as `note_redaction` with the person as subject.
-- Same checks as app.privacy_erase_user: the note must be on one of the person's projects.
create function app.privacy_redact_note(p_user uuid, p_record uuid, p_at timestamptz,
                                        p_reason text)
returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
begin
    if v_studio is null or not app.current_user_has_studio_cap('users.manage') then
        raise exception 'note redaction needs users.manage' using errcode = '42501';
    end if;
    if not exists (select 1 from app.users u where u.id = p_user and u.studio_id = v_studio) then
        raise exception 'no such person' using errcode = '42501';
    end if;
    if not exists (select 1 from app.on_behalf_records r
                   where r.id = p_record and r.studio_id = v_studio)
       or not app.privacy_note_is_theirs(p_record, p_user) then
        raise exception 'note not on their projects' using errcode = '42501';
    end if;
    perform app.privacy_redact_core(p_record, p_at);
    insert into app.privacy_requests
        (studio_id, kind, subject_user, record_ids, at, by_user, reason)
    values (v_studio, 'note_redaction', p_user, array[p_record], p_at, app.current_user_id(),
            p_reason);
end
$$;

-- Log a personal-data export (no content).
create function app.privacy_log_export(p_user uuid, p_at timestamptz, p_reason text)
returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
begin
    if v_studio is null or not app.current_user_has_studio_cap('users.manage') then
        raise exception 'privacy export needs users.manage' using errcode = '42501';
    end if;
    if not exists (select 1 from app.users u where u.id = p_user and u.studio_id = v_studio) then
        raise exception 'no such person' using errcode = '42501';
    end if;
    insert into app.privacy_requests (studio_id, kind, subject_user, at, by_user, reason)
    values (v_studio, 'export', p_user, p_at, app.current_user_id(), p_reason);
end
$$;

-- The person's sessions (sessions are not readable by xp_app): how many, and the last seen.
create function app.privacy_session_summary(p_user uuid)
returns table (sessions integer, last_seen_at timestamptz)
language plpgsql stable security definer
set search_path = app, pg_temp
as $$
begin
    if not app.current_user_has_studio_cap('users.manage') then
        raise exception 'needs users.manage' using errcode = '42501';
    end if;
    return query
    select count(*)::integer, max(s.last_seen_at)
    from app.sessions s
    where s.user_id = p_user and s.studio_id = app.current_studio_id()
      and s.preview_target_id is null;
end
$$;

-- Replay every logged erasure and redaction, oldest first (after a restore brought old values
-- back). Idempotent. Owner only: restore.sh runs it as the superuser.
create function app.privacy_reapply() returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_req record;
    v_record uuid;
    v_count integer := 0;
begin
    for v_req in
        select * from app.privacy_requests where kind in ('erasure', 'note_redaction')
        order by at, id
    loop
        if v_req.kind = 'erasure' then
            perform app.privacy_erase_core(v_req.subject_user, v_req.at);
        end if;
        foreach v_record in array v_req.record_ids loop
            perform app.privacy_redact_core(v_record, v_req.at);
        end loop;
        v_count := v_count + 1;
    end loop;
    return v_count;
end
$$;

revoke all on function app.current_user_has_studio_cap(text) from public;
revoke all on function app.privacy_redaction_text(timestamptz) from public;
revoke all on function app.privacy_scrub(jsonb, text[], text[], text) from public;
revoke all on function app.privacy_erase_core(uuid, timestamptz) from public;
revoke all on function app.privacy_redact_core(uuid, timestamptz) from public;
revoke all on function app.privacy_note_is_theirs(uuid, uuid) from public;
revoke all on function app.privacy_erase_user(uuid, timestamptz, text, uuid[]) from public;
revoke all on function app.privacy_redact_note(uuid, uuid, timestamptz, text) from public;
revoke all on function app.privacy_drop_exports(uuid, uuid[], timestamptz) from public;
revoke all on function app.privacy_log_export(uuid, timestamptz, text) from public;
revoke all on function app.privacy_session_summary(uuid) from public;
revoke all on function app.privacy_reapply() from public;

grant execute on function app.current_user_has_studio_cap(text) to xp_app;
grant execute on function app.privacy_redaction_text(timestamptz) to xp_app;
grant execute on function app.privacy_note_is_theirs(uuid, uuid) to xp_app;
grant execute on function app.privacy_erase_user(uuid, timestamptz, text, uuid[]) to xp_app;
grant execute on function app.privacy_redact_note(uuid, uuid, timestamptz, text) to xp_app;
grant execute on function app.privacy_log_export(uuid, timestamptz, text) to xp_app;
grant execute on function app.privacy_session_summary(uuid) to xp_app;

-- Media batches: what an Admin's "Delete this project's media" soft-deleted, for undo.
create table app.media_batch (
    id          uuid primary key default uuidv7(),
    studio_id   uuid not null references app.studios (id),
    project_id  uuid not null,
    file_ids    uuid[] not null check (cardinality(file_ids) > 0),
    bytes       bigint not null check (bytes >= 0),
    deleted_at  timestamptz not null,
    deleted_by  uuid not null,
    restored_at timestamptz null,
    restored_by uuid null,
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    foreign key (deleted_by, studio_id) references app.users (id, studio_id),
    foreign key (restored_by, studio_id) references app.users (id, studio_id),
    check ((restored_at is null) = (restored_by is null))
);
create index media_batch_project_idx on app.media_batch (project_id, deleted_at desc);

alter table app.media_batch enable row level security;
alter table app.media_batch force row level security;
create policy owner_all on app.media_batch as permissive for all to xp_migrator
    using (true) with check (true);
create policy app_select on app.media_batch as permissive for select to xp_app
    using (project_id in (select app.visible_project_ids())
           and (select app.current_user_has_studio_cap('settings.manage')));
grant select on app.media_batch to xp_app;

-- Soft-delete every live file of an archived project (originals of review files, finals and
-- briefs; their renditions follow the files in the purge) as one batch. Outcome
-- `project_not_archived`, or `ok` with the counts (0 files: nothing recorded).
create function app.media_delete_project(p_project uuid, p_at timestamptz)
returns table (outcome text, files integer, bytes bigint)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
#variable_conflict use_column
declare
    v_studio uuid := app.current_studio_id();
    v_by uuid := app.current_user_id();
    v_archived boolean;
    v_ids uuid[];
    v_bytes bigint;
begin
    if v_studio is null or not app.current_user_has_studio_cap('settings.manage') then
        raise exception 'media deletion needs settings.manage' using errcode = '42501';
    end if;
    select p.archived_at is not null into v_archived
    from app.projects p
    where p.id = p_project and p.studio_id = v_studio
      and p.id in (select app.visible_project_ids())
    for no key update;
    if not found then
        raise exception 'no such project' using errcode = '42501';
    end if;
    if not v_archived then
        return query select 'project_not_archived'::text, 0, 0::bigint;
        return;
    end if;
    with gone as (
        update app.files f set deleted_at = p_at, deleted_by = v_by
        where f.project_id = p_project and f.studio_id = v_studio and f.deleted_at is null
        returning f.id, f.size_bytes
    )
    select coalesce(array_agg(id order by id), '{}'), coalesce(sum(size_bytes), 0)::bigint
    into v_ids, v_bytes from gone;
    if cardinality(v_ids) > 0 then
        insert into app.media_batch (studio_id, project_id, file_ids, bytes, deleted_at, deleted_by)
        values (v_studio, p_project, v_ids, v_bytes, p_at, v_by);
    end if;
    return query select 'ok'::text, cardinality(v_ids), v_bytes;
end
$$;

-- Undo the newest batch of the project. Outcomes: `nothing_to_restore` (no batch left to
-- undo), `too_late_to_restore` (a file of it has been queued for purge: its objects are going
-- or gone), or `ok` with the number of files restored.
create function app.media_restore_project(p_project uuid, p_at timestamptz)
returns table (outcome text, files integer)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
#variable_conflict use_column
declare
    v_studio uuid := app.current_studio_id();
    v_by uuid := app.current_user_id();
    v_batch app.media_batch;
    v_n integer;
begin
    if v_studio is null or not app.current_user_has_studio_cap('settings.manage') then
        raise exception 'media restore needs settings.manage' using errcode = '42501';
    end if;
    perform 1 from app.projects p
    where p.id = p_project and p.studio_id = v_studio
      and p.id in (select app.visible_project_ids())
    for no key update;
    if not found then
        raise exception 'no such project' using errcode = '42501';
    end if;
    select * into v_batch from app.media_batch b
    where b.project_id = p_project and b.restored_at is null
    order by b.deleted_at desc, b.id desc
    limit 1;
    if not found then
        return query select 'nothing_to_restore'::text, 0;
        return;
    end if;
    -- Lock the batch's files first (gate C-8): a purge in flight holds them (`for update skip
    -- locked`) until it has flagged them, so the check below sees its flag; once locked here,
    -- the purge skips them.
    perform 1 from app.files f where f.id = any(v_batch.file_ids) order by f.id for update;
    if exists (select 1 from app.files f
               where f.id = any(v_batch.file_ids) and 'objects_purged' = any(f.flags)) then
        return query select 'too_late_to_restore'::text, 0;
        return;
    end if;
    update app.files f set deleted_at = null, deleted_by = null
    where f.id = any(v_batch.file_ids) and f.deleted_at = v_batch.deleted_at;
    get diagnostics v_n = row_count;
    update app.media_batch b set restored_at = p_at, restored_by = v_by where b.id = v_batch.id;
    return query select 'ok'::text, v_n;
end
$$;

revoke all on function app.media_delete_project(uuid, timestamptz) from public;
revoke all on function app.media_restore_project(uuid, timestamptz) from public;
grant execute on function app.media_delete_project(uuid, timestamptz) to xp_app;
grant execute on function app.media_restore_project(uuid, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- H3: decision-history export (D3, D6)
------------------------------------------------------------------------------------------
--
-- * `history.export` (StudioOnly, project-scoped) for the built-in Lead and Admin of existing
--   studios (freshly seeded studios get it from `db::roles`). Custom roles are not touched.
-- * `app.decision_exports`: one row per PDF export. The CSV is served at once and leaves no
--   row (its audit entry holds the fingerprint). The requester reads and inserts their own rows
--   (`xp_app`); the worker reads and finishes them only through the definer functions below.
-- * Job kind `decision_export_pdf`, enqueued by the request side with the export id as its only
--   payload (no names, no notes).
-- * Objects: `exports/{studio}/{export}/source.html` (the API writes it, the worker deletes it
--   after printing) and `exports/{studio}/{export}/export.pdf`. Both are gone 24 h after the
--   request: `app.worker_exports_sweep` deletes the expired rows and returns their keys for the
--   collector.

create table app.decision_exports (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    requested_by uuid not null references app.users (id),
    format       text not null check (format in ('pdf')),
    status       text not null default 'queued'
                 check (status in ('queued', 'ready', 'failed', 'expired')),
    rows         integer not null check (rows >= 0),
    fingerprint  text not null check (fingerprint ~ '^[0-9a-f]{64}$'),
    object_key   text null,
    bytes        bigint null check (bytes is null or bytes >= 0),
    created_at   timestamptz not null,
    expires_at   timestamptz not null,
    finished_at  timestamptz null,
    check (expires_at > created_at),
    check ((status = 'ready') = (object_key is not null)),
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade
);
create index decision_exports_expires_idx on app.decision_exports (expires_at);
create index decision_exports_requester_idx on app.decision_exports (requested_by, created_at desc);

alter table app.decision_exports enable row level security;
alter table app.decision_exports force row level security;
create policy owner_all on app.decision_exports as permissive for all to xp_migrator
    using (true) with check (true);
-- The requester only, a studio user, in their own studio, on a project they can see. Whether
-- they hold `history.export` is checked in code (domain::can) before any query.
create policy app_select on app.decision_exports as permissive for select to xp_app
    using (
        studio_id = (select app.current_studio_id())
        and requested_by = (select app.current_user_id())
        and (select app.current_side()) = 'studio'
    );
create policy app_insert on app.decision_exports as permissive for insert to xp_app
    with check (
        studio_id = (select app.current_studio_id())
        and requested_by = (select app.current_user_id())
        and (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and status = 'queued' and object_key is null and bytes is null and finished_at is null
    );
grant select on app.decision_exports to xp_app;
grant insert (id, studio_id, project_id, requested_by, format, status, rows, fingerprint,
              created_at, expires_at)
    on app.decision_exports to xp_app;

-- The job kind. The list is 0022's plus `decision_export_pdf` (request side only).
alter table app.jobs drop constraint jobs_kind_check;
alter table app.jobs add constraint jobs_kind_check check (kind in (
    'process_video', 'process_image', 'process_model', 'process_final', 'process_brief',
    'render_model_poster', 'comment_snapshot', 'expire_uploads', 'gc_objects',
    'decision_export_pdf'));

drop policy app_insert on app.jobs;
create policy app_insert on app.jobs as permissive for insert to xp_app
    with check (
        studio_id = (select app.current_studio_id())
        and kind in ('process_video', 'process_image', 'process_model', 'process_final',
                     'process_brief', 'comment_snapshot', 'decision_export_pdf')
        and status = 'queued' and attempts = 0 and lease_token is null
    );

-- 0022's enqueue, with `decision_export_pdf`.
create or replace function app.job_enqueue(
    p_id uuid, p_studio uuid, p_kind text, p_payload jsonb, p_key text, p_priority smallint,
    p_run_after timestamptz, p_max_attempts integer, p_now timestamptz
) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
begin
    if p_studio is null
       or p_studio is distinct from app.current_studio_id()
       or p_kind not in ('process_video', 'process_image', 'process_model', 'process_final',
                         'process_brief', 'comment_snapshot', 'decision_export_pdf') then
        raise exception 'job_enqueue refused' using errcode = '42501';
    end if;
    insert into app.jobs
        (id, studio_id, kind, payload, idempotency_key, priority, status, run_after,
         attempts, max_attempts, created_at, updated_at)
    values
        (p_id, p_studio, p_kind, p_payload, p_key, p_priority, 'queued', p_run_after,
         0, p_max_attempts, p_now, p_now)
    on conflict (studio_id, idempotency_key) do nothing
    returning id into v_id;
    if v_id is null then
        select j.id into v_id
        from app.jobs j
        where j.studio_id = p_studio and j.idempotency_key = p_key;
    end if;
    return v_id;
end
$$;

-- The worker's side: what to print, and the outcome. Keys are fixed by the export's own ids,
-- so a worker can never point an export at another object.
create function app.worker_export_source(p_id uuid)
returns table (studio_id uuid, status text, source_key text, pdf_key text, expires_at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select e.studio_id, e.status,
           'exports/' || e.studio_id || '/' || e.id || '/source.html',
           'exports/' || e.studio_id || '/' || e.id || '/export.pdf',
           e.expires_at
    from app.decision_exports e
    where e.id = p_id
$$;

-- Finish a queued export: `ready` with the PDF's key and size, or `failed`. Returns whether it
-- changed the row (false when the export is gone, expired or already finished).
create function app.worker_export_done(p_id uuid, p_key text, p_bytes bigint, p_ok boolean,
                                       p_now timestamptz)
returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_changed integer;
begin
    if p_ok and (p_key is null or p_bytes is null or p_bytes < 0) then
        raise exception 'worker_export_done: a ready export needs its key and size'
            using errcode = '22023';
    end if;
    update app.decision_exports e
    set status = case when p_ok then 'ready' else 'failed' end,
        object_key = case when p_ok then p_key end,
        bytes = case when p_ok then p_bytes end,
        finished_at = p_now
    where e.id = p_id and e.status = 'queued' and e.expires_at > p_now
      and (not p_ok or p_key = 'exports/' || e.studio_id || '/' || e.id || '/export.pdf');
    get diagnostics v_changed = row_count;
    return v_changed = 1;
end
$$;

-- Delete exports past their expiry; returns every object key they may have left behind.
create function app.worker_exports_sweep(p_now timestamptz)
returns table (studio_id uuid, object_key text)
language sql volatile security definer
set search_path = app, pg_temp
as $$
    with gone as (
        delete from app.decision_exports e
        where e.expires_at <= p_now
        returning e.studio_id, e.id
    )
    select g.studio_id, k.key
    from gone g
    cross join lateral (values
        ('exports/' || g.studio_id || '/' || g.id || '/source.html'),
        ('exports/' || g.studio_id || '/' || g.id || '/export.pdf')) as k (key)
$$;

revoke all on function app.worker_export_source(uuid) from public;
revoke all on function app.worker_export_done(uuid, text, bigint, boolean, timestamptz) from public;
revoke all on function app.worker_exports_sweep(timestamptz) from public;
grant execute on function app.worker_export_source(uuid) to xp_worker;
grant execute on function app.worker_export_done(uuid, text, bigint, boolean, timestamptz) to xp_worker;
grant execute on function app.worker_exports_sweep(timestamptz) to xp_worker;

-- H3 grant: history.export for the built-in Lead and Admin of existing studios (D3).
insert into app.role_capabilities (role_id, studio_id, cap_key)
select r.id, r.studio_id, 'history.export'
from app.roles r
where r.is_builtin and r.builtin_key in ('admin', 'lead')
on conflict (role_id, cap_key) do nothing;

------------------------------------------------------------------------------------------
-- H8: backup outcomes (D20). The nightly pg_dump, the nightly WAL-G base backup and the restore
-- drills each report here through app.ops_record_backup, called with psql as the superuser
-- inside the postgres container (deploy/backup/*.sh). The watchdog (H7, role xp_ops) alerts from
-- it. No names, no contacts: a kind, an outcome, a size and a short detail line.
create table app.ops_backup_runs (
    id      uuid primary key default uuidv7(),
    kind    text not null check (kind in ('dump', 'base', 'drill')),
    ok      boolean not null,
    at      timestamptz not null default now(),
    bytes   bigint null check (bytes is null or bytes >= 0),
    detail  text not null default '' check (char_length(detail) <= 500)
);
create index ops_backup_runs_kind_at_idx on app.ops_backup_runs (kind, at desc);
revoke all on app.ops_backup_runs from public;
alter table app.ops_backup_runs enable row level security;
alter table app.ops_backup_runs force row level security;
create policy owner_all on app.ops_backup_runs as permissive for all to xp_migrator
    using (true) with check (true);

-- Record one outcome. Owner and superuser only (not xp_app, not xp_worker): the application can
-- neither forge a good backup nor hide a failed one.
create function app.ops_record_backup(p_kind text, p_ok boolean, p_bytes bigint, p_detail text)
returns uuid
language sql volatile security definer
set search_path = app, pg_temp
as $$
    insert into app.ops_backup_runs (kind, ok, bytes, detail)
    values (p_kind, p_ok, p_bytes, left(coalesce(p_detail, ''), 500))
    returning id
$$;

-- The newest outcome of each kind, and the newest good one: what the watchdog needs to alert on
-- ("no good dump or base backup in 26 hours", "the last run failed").
create function app.ops_backup_status()
returns table (kind text, last_at timestamptz, last_ok boolean, last_ok_at timestamptz, last_bytes bigint)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select k.kind,
           (select r.at from app.ops_backup_runs r where r.kind = k.kind order by r.at desc, r.id desc limit 1),
           (select r.ok from app.ops_backup_runs r where r.kind = k.kind order by r.at desc, r.id desc limit 1),
           (select max(r.at) from app.ops_backup_runs r where r.kind = k.kind and r.ok),
           (select r.bytes from app.ops_backup_runs r where r.kind = k.kind and r.ok order by r.at desc, r.id desc limit 1)
    from (values ('dump'), ('base'), ('drill')) as k (kind)
$$;

revoke all on function app.ops_record_backup(text, boolean, bigint, text) from public;
revoke all on function app.ops_backup_status() from public;

-- The watchdog role (H7 creates xp_ops) reads the status. H7 is merged after this section and
-- may not exist yet when it runs: grant when the role is there; H7's own section repeats it.
do $$
begin
    if exists (select 1 from pg_roles where rolname = 'xp_ops') then
        execute 'grant execute on function app.ops_backup_status() to xp_ops';
    end if;
end
$$;

------------------------------------------------------------------------------------------
-- H6: sign-in hygiene (README launch blockers) and security hardening.
------------------------------------------------------------------------------------------
--
-- * A daily ceiling on wrong codes per identifier AND browser (gate S-1/C-5 ruling):
--   `otp_challenges` counts its failed attempts apart from the successful one, and the capped
--   verification `app.auth_verify_otp(…, p_max_failures, p_failure_window)` refuses ('capped')
--   once the identifier has p_max_failures failures in the window on challenges of the browser
--   binding that is trying now, even with a fresh, right code. Another browser (the real person)
--   with no failures of its own still signs in, so knowing someone's email no longer locks them
--   out. It counts decoy challenges (unknown, staff, malformed identifiers) the same way, so the
--   answer reveals nothing about who has an account. The window is judged on `expires_at` (set
--   from the API's injected clock); a challenge lives 10 minutes, so it is the window plus 10
--   minutes.
-- * Per identifier, across browsers, the same number of failures within the window records one
--   `app.ops_sign_in_alerts` row per person per IST day (only for an identifier that is a
--   person's email or phone) and tells the API, which raises an Admin alert (a log line until
--   Plan 7's alerts merge). An Admin clears a person's lock with
--   `app.auth_clear_sign_in_lock(user)` (users.manage; audited by the API).
-- * `app.auth_purge(now)`: the worker deletes expired challenges after 24 h, send-log rows after
--   48 h, ended sessions after 30 days and invitation throttle rows after 7 days. Every window
--   that reads those rows is shorter (15 min / 1 h / 24 h send and failure windows, 1 h / 24 h
--   invitation windows).
-- * Functions created later by the owner in `app` are not executable by PUBLIC by default.

alter table app.otp_challenges
    add column failed_attempts integer not null default 0 check (failed_attempts >= 0);
-- Before this column, an unconsumed challenge's attempts were all failures.
update app.otp_challenges set failed_attempts = attempts where consumed_at is null;

create index otp_challenges_identifier_idx on app.otp_challenges (studio_id, identifier, expires_at);
create index otp_challenges_expires_idx on app.otp_challenges (expires_at);
create index otp_send_log_sent_idx on app.otp_send_log (sent_at);
create index sessions_expires_idx on app.sessions (expires_at);
create index invite_throttle_log_at_idx on app.invite_throttle_log (at);

-- Wrong codes for p_identifier within p_window before p_now (decoys included): on challenges
-- of the browser binding p_binding, or of every browser when p_binding is null.
create function app.otp_failures_today(
    p_studio uuid, p_identifier text, p_now timestamptz, p_window interval, p_binding bytea
) returns bigint
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce(sum(c.failed_attempts), 0)::bigint
    from app.otp_challenges c
    where c.studio_id = p_studio
      and c.identifier = p_identifier
      and c.expires_at > p_now - p_window
      and (p_binding is null or c.browser_binding = p_binding)
$$;

-- One row per person and IST day on which their identifier (email or phone) reached the
-- per-identifier alert threshold of wrong codes, across browsers. No contact, no name: the
-- person's id, the day, the count. The API raises the Admin alert when the row is new; H7's
-- watchdog (xp_ops) may read it too.
create table app.ops_sign_in_alerts (
    studio_id uuid not null references app.studios (id),
    user_id   uuid not null,
    day       date not null,
    failures  integer not null check (failures > 0),
    at        timestamptz not null,
    primary key (studio_id, user_id, day),
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);
alter table app.ops_sign_in_alerts enable row level security;
alter table app.ops_sign_in_alerts force row level security;
create policy owner_all on app.ops_sign_in_alerts as permissive for all to xp_migrator
    using (true) with check (true);
revoke all on app.ops_sign_in_alerts from public;

-- The earlier verification keeps its contract (an older API image may still call it during a
-- release) and now also counts its failures.
create or replace function app.auth_verify_otp(
    p_challenge_id uuid, p_code_hash bytea, p_browser_binding bytea, p_now timestamptz,
    p_max_attempts integer
) returns table (studio_id uuid, identifier text, channel text)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
#variable_conflict use_column
begin
    return query
    select v.studio_id, v.identifier, v.channel
    from app.auth_verify_otp(p_challenge_id, p_code_hash, p_browser_binding, p_now,
                             p_max_attempts, null, null) v
    where v.outcome = 'ok';
end
$$;

-- One verification attempt at p_now, with the daily ceiling. Returns
--   ('ok', studio, identifier, channel, null): the code and browser binding match; consumed;
--   ('capped', null, null, null, null): the identifier already has p_max_failures wrong codes
--      within p_failure_window from the browser binding p_browser_binding; nothing is counted
--      or consumed;
--   ('failed', studio, identifier, null, alert_user): a wrong code (counted; the attempt that
--      reaches p_max_attempts burns the challenge). alert_user is set once per person and IST
--      day, by the failure that brings the identifier (every browser) to p_max_failures;
--   no row: unknown, consumed or expired challenge.
-- A null p_max_failures disables the ceiling and the alert. Run on the pool (autocommit).
create function app.auth_verify_otp(
    p_challenge_id uuid, p_code_hash bytea, p_browser_binding bytea, p_now timestamptz,
    p_max_attempts integer, p_max_failures integer, p_failure_window interval
) returns table (outcome text, studio_id uuid, identifier text, channel text, alert_user uuid)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
#variable_conflict use_column
declare
    v app.otp_challenges%rowtype;
    v_attempts integer;
    v_total bigint;
    v_alert uuid;
begin
    select * into v
    from app.otp_challenges c
    where c.id = p_challenge_id
      and c.consumed_at is null
    for update;
    if not found or v.expires_at <= p_now then
        return;
    end if;

    if p_max_failures is not null then
        -- Serialise attempts on one identifier so concurrent guesses cannot pass the ceiling.
        perform pg_advisory_xact_lock(
            hashtextextended('xp_otp_failures:' || v.studio_id::text || ':' || v.identifier, 0));
        if app.otp_failures_today(v.studio_id, v.identifier, p_now, p_failure_window,
                                  p_browser_binding)
           >= p_max_failures then
            return query select 'capped'::text, null::uuid, null::text, null::text, null::uuid;
            return;
        end if;
    end if;

    v_attempts := v.attempts + 1;
    if v.code_hash = p_code_hash and v.browser_binding = p_browser_binding then
        update app.otp_challenges c
        set attempts = v_attempts, consumed_at = p_now
        where c.id = v.id;
        return query select 'ok'::text, v.studio_id, v.identifier, v.channel, null::uuid;
        return;
    end if;

    update app.otp_challenges c
    set attempts = v_attempts,
        failed_attempts = c.failed_attempts + 1,
        consumed_at = case when v_attempts >= p_max_attempts then p_now end
    where c.id = v.id;

    -- The per-identifier alert: every browser's failures, once per person and IST day.
    if p_max_failures is not null then
        v_total := app.otp_failures_today(v.studio_id, v.identifier, p_now, p_failure_window,
                                          null);
        if v_total >= p_max_failures then
            insert into app.ops_sign_in_alerts as a (studio_id, user_id, day, failures, at)
            select v.studio_id, u.id, (p_now at time zone 'Asia/Kolkata')::date, v_total, p_now
            from app.users u
            where u.studio_id = v.studio_id
              and (lower(u.email::text) = lower(v.identifier) or u.phone = v.identifier)
            order by u.id
            limit 1
            on conflict do nothing
            returning a.user_id into v_alert;
        end if;
    end if;
    return query select 'failed'::text, v.studio_id, v.identifier, null::text, v_alert;
end
$$;

-- Delete sign-in rows past their retention at p_now; returns how many of each.
create function app.auth_purge(p_now timestamptz)
returns table (challenges bigint, send_log bigint, sessions bigint, invite_log bigint)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_challenges bigint;
    v_send_log bigint;
    v_sessions bigint;
    v_invite_log bigint;
begin
    delete from app.otp_challenges c where c.expires_at < p_now - interval '24 hours';
    get diagnostics v_challenges = row_count;
    delete from app.otp_send_log l where l.sent_at < p_now - interval '48 hours';
    get diagnostics v_send_log = row_count;
    delete from app.sessions s where s.expires_at < p_now - interval '30 days';
    get diagnostics v_sessions = row_count;
    delete from app.invite_throttle_log l where l.at < p_now - interval '7 days';
    get diagnostics v_invite_log = row_count;
    return query select v_challenges, v_send_log, v_sessions, v_invite_log;
end
$$;

revoke all on function app.otp_failures_today(uuid, text, timestamptz, interval, bytea) from public;
revoke all on function app.auth_verify_otp(uuid, bytea, bytea, timestamptz, integer, integer, interval) from public;
revoke all on function app.auth_purge(timestamptz) from public;
grant execute on function app.auth_verify_otp(uuid, bytea, bytea, timestamptz, integer, integer, interval) to xp_app;
grant execute on function app.auth_purge(timestamptz) to xp_worker;

-- Clear a person's sign-in lock (gate P-2): forget the wrong codes on their email and phone, in
-- every browser. Returns how many challenges had failures. An active studio user with
-- users.manage only, for a person of their studio (insufficient_privilege otherwise); the API
-- audits it (`user.sign_in_lock_cleared`).
create function app.auth_clear_sign_in_lock(p_user uuid) returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.current_studio_id();
    v_contacts text[];
    v_n integer;
begin
    if v_studio is null or not app.current_user_has_studio_cap('users.manage') then
        raise exception 'clearing a sign-in lock needs users.manage' using errcode = '42501';
    end if;
    select array_remove(array[lower(u.email::text), lower(u.phone)], null) into v_contacts
    from app.users u where u.id = p_user and u.studio_id = v_studio;
    if not found then
        raise exception 'no such person' using errcode = '42501';
    end if;
    update app.otp_challenges c set failed_attempts = 0
    where c.studio_id = v_studio and lower(c.identifier) = any(v_contacts)
      and c.failed_attempts > 0;
    get diagnostics v_n = row_count;
    return v_n;
end
$$;
revoke all on function app.auth_clear_sign_in_lock(uuid) from public;
grant execute on function app.auth_clear_sign_in_lock(uuid) to xp_app;

-- Functions the owner creates in `app` from now on are not executable by PUBLIC unless granted.
-- Without `in schema`: the PUBLIC execute grant is a global default, which a per-schema entry
-- cannot revoke (gate S-3).
alter default privileges for role xp_migrator revoke execute on functions from public;

------------------------------------------------------------------------------------------
-- H4: abuse limits (D7) and the burst query (D9)
------------------------------------------------------------------------------------------
-- 1. The record limit counts a recorder's on-behalf records of the last hour, across every
--    project, before a `/record` route runs: an index by recorder.
-- 2. `app.on_behalf_recorded_since(p_user, p_since)`: that count, for the caller only. A
--    definer function, so a project the recorder no longer sees (row-level security) still
--    counts; another user's count is never readable (it answers 0).
-- 3. `app.ops_record_bursts(p_window, p_threshold, p_now)`: every recorder with at least
--    `p_threshold` records in `(p_now - p_window, p_now]`, with the studio name, the count, the
--    first and last instants and the project codes. Never a note. Executable by the owner only
--    here; H7 grants it to `xp_ops` (the watchdog). Dedupe is the caller's (one alert per
--    recorder per hour, by dedupe key).

create index on_behalf_records_recorder_idx
    on app.on_behalf_records (studio_id, recorded_by, recorded_at desc);

create function app.on_behalf_recorded_since(p_user uuid, p_since timestamptz)
returns bigint
language sql stable security definer
set search_path = app, pg_temp
as $$
    select count(*)
    from app.on_behalf_records r
    where p_user = (select app.current_user_id())
      and r.studio_id = (select app.current_studio_id())
      and r.recorded_by = p_user
      and r.recorded_at > p_since
$$;

revoke all on function app.on_behalf_recorded_since(uuid, timestamptz) from public;
grant execute on function app.on_behalf_recorded_since(uuid, timestamptz) to xp_app;

create function app.ops_record_bursts(p_window interval, p_threshold int, p_now timestamptz)
returns table (studio_id uuid, recorded_by uuid, name text, n int, first_at timestamptz,
               last_at timestamptz, projects text[])
language sql stable security definer
set search_path = app, pg_temp
as $$
    select r.studio_id,
           r.recorded_by,
           u.display_name,
           count(*)::int,
           min(r.recorded_at),
           max(r.recorded_at),
           array_agg(distinct p.code order by p.code)
    from app.on_behalf_records r
    join app.users u on u.id = r.recorded_by and u.studio_id = r.studio_id
    join app.projects p on p.id = r.project_id and p.studio_id = r.studio_id
    where r.recorded_at > p_now - p_window
      and r.recorded_at <= p_now
    group by r.studio_id, r.recorded_by, u.display_name
    having count(*) >= p_threshold
    order by r.studio_id, count(*) desc, r.recorded_by
$$;

revoke all on function app.ops_record_bursts(interval, int, timestamptz) from public;
