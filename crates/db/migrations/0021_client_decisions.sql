-- Plan 3B: client decisions recorded by the studio on the client's behalf, a client-safe
-- project history, withdrawable final releases, and the new role defaults.
--
-- 1. app.on_behalf_records (D1, D3): one immutable row per client decision the studio recorded
--    (how and when the client agreed, the note the client reads verbatim, who recorded it).
--    A decision row points to its record through `on_behalf_id`; "recorded by the studio" is
--    exactly `on_behalf_id is not null`.
-- 2. app.project_history (D10): append-only, client-safe events written in the same transaction
--    as the decision; backfilled here from the confirmations, decided requests and releases
--    that already exist.
-- 3. The honesty backstop (D5): app.guard_client_decision() refuses a studio context that turns
--    a row into a client decision without a matching record, and a client context that attaches
--    a record or names someone else as the actor; a decided row never changes its decision, and
--    a new row never starts decided (gate S-1). A record needs an open subject of its project
--    (S-2); a history row must match the decision it tells (S-3); a project is `confirmed` only
--    with a confirmed snapshot (C-4). A context without a user is not checked.
-- 4. Withdrawing released finals (D11): versions gain `ever_released` and the withdrawal
--    columns; every rule that meant "this version was ever released" now reads `ever_released`
--    (the item guard, soft_delete_version, soft_delete_slot). The client select policy on
--    versions keeps `released_at is not null` (released now).
-- 5. Grants and data: client_decision.record for the built-in Lead and Admin roles,
--    final.upload for the built-in Artist and Freelancer roles (D2, D13); custom roles are not
--    touched. Existing EXR files without a view keep 'standard', what they were rendered with
--    (D14).

------------------------------------------------------------------------------------------
-- 1. On-behalf records
------------------------------------------------------------------------------------------

create table app.on_behalf_records (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    subject_kind text not null check (subject_kind in ('plan_confirmation', 'date_change_decision')),
    subject_id   uuid not null,
    via          text not null check (via in ('call', 'meeting', 'email', 'whatsapp', 'other')),
    agreed_on    date not null,
    note         text not null check (char_length(btrim(note)) between 1 and 300),
    recorded_by  uuid not null,
    recorded_at  timestamptz not null,
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    foreign key (recorded_by, studio_id) references app.users (id, studio_id),
    unique (id, studio_id),
    unique (id, project_id, studio_id),
    -- What a history row links: the record of exactly its subject (gate S-3).
    unique (id, project_id, studio_id, subject_id),
    -- One record per decision (a second is 409 in the API, gate S-2).
    constraint on_behalf_records_one_per_subject unique (subject_kind, subject_id)
);
create index on_behalf_records_project_idx on app.on_behalf_records (project_id, recorded_at);

------------------------------------------------------------------------------------------
-- 2. Project history
------------------------------------------------------------------------------------------

create table app.project_history (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    kind         text not null
                 check (kind in ('plan_confirmed', 'date_change_approved', 'date_change_declined',
                                 'finals_released', 'finals_withdrawn')),
    at           timestamptz not null,
    -- The IST day it happened: `agreed_on` for a recorded decision.
    happened_on  date not null,
    actor_side   text not null check (actor_side in ('client', 'studio')),
    -- No foreign key: history survives the people in it (client actors' names are in `facts`).
    actor_id     uuid null,
    on_behalf_id uuid null,
    subject_id   uuid not null,
    -- Client-safe values only (see Plan 3B D10).
    facts        jsonb not null default '{}' check (jsonb_typeof(facts) = 'object'),
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    -- The record of this row's own subject (gate S-3).
    foreign key (on_behalf_id, project_id, studio_id, subject_id)
        references app.on_behalf_records (id, project_id, studio_id, subject_id),
    unique (id, studio_id),
    -- Gate S-3 / C-3: a client decision is the client's own (no record) or the studio's with a
    -- record; releases and withdrawals are the studio's and carry none.
    constraint project_history_honest_check check (
        case when kind in ('plan_confirmed', 'date_change_approved', 'date_change_declined')
             then (actor_side = 'studio') = (on_behalf_id is not null)
             else actor_side = 'studio' and on_behalf_id is null
        end)
);
create index project_history_project_idx
    on app.project_history (project_id, happened_on desc, at desc);

------------------------------------------------------------------------------------------
-- Links from the decision rows
------------------------------------------------------------------------------------------

alter table app.plan_snapshots
    add column on_behalf_id uuid null,
    add constraint plan_snapshots_on_behalf_fkey
        foreign key (on_behalf_id, project_id, studio_id)
        references app.on_behalf_records (id, project_id, studio_id),
    add constraint plan_snapshots_on_behalf_status_check
        check (on_behalf_id is null or status in ('confirmed', 'superseded'));
create unique index plan_snapshots_on_behalf_key on app.plan_snapshots (on_behalf_id)
    where on_behalf_id is not null;

alter table app.date_change_requests
    add column on_behalf_id uuid null,
    add constraint date_change_requests_on_behalf_fkey
        foreign key (on_behalf_id, project_id, studio_id)
        references app.on_behalf_records (id, project_id, studio_id),
    add constraint date_change_requests_on_behalf_status_check
        check (on_behalf_id is null or status in ('approved', 'declined'));
create unique index date_change_requests_on_behalf_key on app.date_change_requests (on_behalf_id)
    where on_behalf_id is not null;

grant update (on_behalf_id) on app.plan_snapshots to xp_app;
grant update (on_behalf_id) on app.date_change_requests to xp_app;

------------------------------------------------------------------------------------------
-- 3. Guards
------------------------------------------------------------------------------------------

-- Whether a record of this project decides exactly this subject. SECURITY DEFINER so the check
-- sees the real row whatever the caller's row-level view.
create function app.on_behalf_matches(p_record uuid, p_project uuid, p_kind text, p_subject uuid)
returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1
        from app.on_behalf_records r
        where r.id = p_record
          and r.studio_id = app.current_studio_id()
          and r.project_id = p_project
          and r.subject_kind = p_kind
          and r.subject_id = p_subject
    )
$$;
revoke all on function app.on_behalf_matches(uuid, uuid, text, uuid) from public;
grant execute on function app.on_behalf_matches(uuid, uuid, text, uuid) to xp_app;

-- Whether `p_subject` is an undecided subject of this project that a record may decide (gate
-- S-2): a sent snapshot, or a pending request. SECURITY DEFINER so the check sees the real row.
create function app.on_behalf_subject_open(p_project uuid, p_kind text, p_subject uuid)
returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case p_kind
        when 'plan_confirmation' then exists (
            select 1 from app.plan_snapshots s
            where s.id = p_subject and s.project_id = p_project
              and s.studio_id = app.current_studio_id() and s.status = 'sent')
        when 'date_change_decision' then exists (
            select 1 from app.date_change_requests r
            where r.id = p_subject and r.project_id = p_project
              and r.studio_id = app.current_studio_id() and r.status = 'pending')
        else false
    end
$$;
revoke all on function app.on_behalf_subject_open(uuid, text, uuid) from public;
grant execute on function app.on_behalf_subject_open(uuid, text, uuid) to xp_app;

-- Whether a history row of a client decision tells the decision as it stands (gate S-3): the
-- subject of this project is decided that way, by `p_actor`, linking exactly `p_record` (null
-- for the client's own decision). SECURITY DEFINER so the check sees the real row.
create function app.history_matches_decision(p_kind text, p_project uuid, p_subject uuid,
                                             p_record uuid, p_actor uuid)
returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case
        when p_kind = 'plan_confirmed' then exists (
            select 1 from app.plan_snapshots s
            where s.id = p_subject and s.project_id = p_project
              and s.studio_id = app.current_studio_id() and s.status = 'confirmed'
              and s.confirmed_by = p_actor and s.on_behalf_id is not distinct from p_record)
        when p_kind in ('date_change_approved', 'date_change_declined') then exists (
            select 1 from app.date_change_requests r
            where r.id = p_subject and r.project_id = p_project
              and r.studio_id = app.current_studio_id()
              and r.status = case p_kind when 'date_change_approved' then 'approved'
                                         else 'declined' end
              and r.decided_by = p_actor and r.on_behalf_id is not distinct from p_record)
        else false
    end
$$;
revoke all on function app.history_matches_decision(text, uuid, uuid, uuid, uuid) from public;
grant execute on function app.history_matches_decision(text, uuid, uuid, uuid, uuid) to xp_app;

-- D5 and gate S-1. For any user context:
-- * a new snapshot starts `sent` and a new request `pending`, with no decision columns
--   (`decision_inserted`);
-- * when a row becomes a client decision (a snapshot `sent -> confirmed`; a request
--   `pending -> approved | declined`), a studio context must name itself as the actor
--   (`client_decision_forged`) and link a record of the same project, kind and subject
--   (`client_decision_unrecorded`); any other context (the client) must link none and be the
--   actor itself (`client_decision_forged`);
-- * a request is withdrawn only by the studio (`client_decision_forged`), as itself, with no
--   record or note (`decision_fixed`);
-- * otherwise the decision columns (`confirmed_by`, `confirmed_at`, `on_behalf_id`;
--   `decided_by`, `decided_at`, `decision_note`, `on_behalf_id`) never change, a decided
--   request never changes its status, and a snapshot's status moves only
--   `sent -> withdrawn | superseded`, `withdrawn -> sent | superseded` and
--   `confirmed -> superseded` (`decision_fixed`).
-- A context without a user (the owner's migrations and fixtures, maintenance) is not checked.
-- SECURITY INVOKER: the record is read through app.on_behalf_matches.
create function app.guard_client_decision() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
    v_actor uuid;
    v_kind text;
begin
    if v_user is null then
        return new;
    end if;
    if tg_table_name = 'plan_snapshots' then
        v_kind := 'plan_confirmation';
        if tg_op = 'INSERT' then
            if new.status <> 'sent' or new.confirmed_by is not null
               or new.confirmed_at is not null or new.on_behalf_id is not null then
                raise exception 'decision_inserted' using errcode = 'P0001';
            end if;
            return new;
        end if;
        if not (old.status = 'sent' and new.status = 'confirmed') then
            if (new.confirmed_by, new.confirmed_at, new.on_behalf_id)
               is distinct from (old.confirmed_by, old.confirmed_at, old.on_behalf_id)
               or (new.status is distinct from old.status
                   and not ((old.status = 'sent' and new.status in ('withdrawn', 'superseded'))
                            or (old.status = 'withdrawn' and new.status in ('sent', 'superseded'))
                            or (old.status = 'confirmed' and new.status = 'superseded'))) then
                raise exception 'decision_fixed' using errcode = 'P0001';
            end if;
            return new;
        end if;
        v_actor := new.confirmed_by;
    else
        v_kind := 'date_change_decision';
        if tg_op = 'INSERT' then
            if new.status <> 'pending' or new.decided_by is not null or new.decided_at is not null
               or new.decision_note is not null or new.on_behalf_id is not null then
                raise exception 'decision_inserted' using errcode = 'P0001';
            end if;
            return new;
        end if;
        if old.status <> 'pending' or new.status = 'pending' then
            if (new.status, new.decided_by, new.decided_at, new.decision_note, new.on_behalf_id)
               is distinct from
               (old.status, old.decided_by, old.decided_at, old.decision_note, old.on_behalf_id) then
                raise exception 'decision_fixed' using errcode = 'P0001';
            end if;
            return new;
        end if;
        if new.status = 'withdrawn' then
            if app.current_side() is distinct from 'studio' then
                raise exception 'client_decision_forged' using errcode = 'P0001';
            end if;
            if new.decided_by is distinct from v_user or new.decision_note is not null
               or new.on_behalf_id is not null then
                raise exception 'decision_fixed' using errcode = 'P0001';
            end if;
            return new;
        end if;
        v_actor := new.decided_by;
    end if;
    -- The row becomes a client decision.
    if app.current_side() = 'studio' then
        if v_actor is distinct from v_user then
            raise exception 'client_decision_forged' using errcode = 'P0001';
        end if;
        if new.on_behalf_id is null
           or not app.on_behalf_matches(new.on_behalf_id, new.project_id, v_kind, new.id) then
            raise exception 'client_decision_unrecorded' using errcode = 'P0001';
        end if;
    else
        if new.on_behalf_id is not null or v_actor is distinct from v_user then
            raise exception 'client_decision_forged' using errcode = 'P0001';
        end if;
    end if;
    return new;
end
$$;
revoke all on function app.guard_client_decision() from public;
grant execute on function app.guard_client_decision() to xp_app;

create trigger plan_snapshots_decision_guard before insert or update on app.plan_snapshots
    for each row execute function app.guard_client_decision();
create trigger date_change_requests_decision_guard before insert or update on app.date_change_requests
    for each row execute function app.guard_client_decision();

-- Records and history are append-only for everyone but the owner (migrations, maintenance).
create function app.guard_append_only() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if current_user <> 'xp_migrator' then
        raise exception 'append_only' using errcode = 'P0001';
    end if;
    if tg_op = 'DELETE' then
        return old;
    end if;
    return new;
end
$$;
revoke all on function app.guard_append_only() from public;
grant execute on function app.guard_append_only() to xp_app;

create trigger on_behalf_records_append_only before update or delete on app.on_behalf_records
    for each row execute function app.guard_append_only();
create trigger project_history_append_only before update or delete on app.project_history
    for each row execute function app.guard_append_only();

-- Gate C-4: a user context sets a project's plan to `confirmed` only when it has a confirmed
-- snapshot (the confirm and record paths write the snapshot first). SECURITY DEFINER so the
-- check sees the real rows.
create function app.guard_plan_confirmed() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if app.current_user_id() is null or new.plan_status is distinct from 'confirmed'
       or (tg_op = 'UPDATE' and old.plan_status = 'confirmed') then
        return new;
    end if;
    if not exists (select 1 from app.plan_snapshots s
                   where s.project_id = new.id and s.status = 'confirmed') then
        raise exception 'plan_unconfirmed' using errcode = 'P0001';
    end if;
    return new;
end
$$;
revoke all on function app.guard_plan_confirmed() from public;
grant execute on function app.guard_plan_confirmed() to xp_app;

create trigger projects_plan_confirmed_guard before insert or update of plan_status on app.projects
    for each row execute function app.guard_plan_confirmed();

------------------------------------------------------------------------------------------
-- 4. Withdrawable releases
------------------------------------------------------------------------------------------

alter table app.versions
    add column ever_released   boolean not null default false,
    add column withdrawn_at    timestamptz null,
    add column withdrawn_by    uuid null,
    add column withdraw_reason text null
        check (withdraw_reason is null or char_length(btrim(withdraw_reason)) between 1 and 300),
    add foreign key (withdrawn_by, studio_id) references app.users (id, studio_id);

update app.versions set ever_released = true where released_at is not null;

alter table app.versions
    add constraint versions_ever_released_final_check check (kind = 'final' or not ever_released),
    add constraint versions_released_is_ever_released_check
        check (released_at is null or ever_released),
    add constraint versions_withdrawal_complete_check
        check ((withdrawn_at is null) = (withdrawn_by is null)
               and (withdrawn_at is null) = (withdraw_reason is null)),
    add constraint versions_withdrawn_not_released_check
        check (withdrawn_at is null or released_at is null);

grant update (ever_released, withdrawn_at, withdrawn_by, withdraw_reason) on app.versions to xp_app;

-- The version guard of 0017, with withdrawals:
-- * `released_at` goes from a value to null only together with a new `withdrawn_at`
--   (a withdrawal); from null to a value only on a never-released version or a withdrawn one,
--   and then `withdrawn_*` become null in the same update (a re-release);
-- * the withdrawal columns change only in those two moves;
-- * `ever_released` only goes false -> true, and is set by the guard itself whenever the
--   version is released (so a release written the Plan 3 way stays valid);
-- * everything else as in 0017. `version_released` stays the error for anything else.
create or replace function app.guard_version_update() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_milestone_kind text;
    v_withdrawal boolean;
    v_rerelease boolean;
begin
    select m.kind into v_milestone_kind from app.milestones m where m.id = new.milestone_id;
    if new.visibility = 'shared' and old.visibility = 'internal'
       and v_milestone_kind = 'internal' then
        raise exception 'internal_milestone' using errcode = 'P0001';
    end if;
    -- (A released review version is refused by the table's check constraint.)
    if new.kind = 'final' and new.released_at is not null and old.released_at is null
       and v_milestone_kind is distinct from 'delivery' then
        raise exception 'not_delivery_milestone' using errcode = 'P0001';
    end if;
    if old.ever_shared and not new.ever_shared then
        raise exception 'version_ever_shared' using errcode = 'P0001';
    end if;
    if old.client_number is not null and new.client_number is distinct from old.client_number then
        raise exception 'client_number_fixed' using errcode = 'P0001';
    end if;
    if old.ever_released and not new.ever_released then
        raise exception 'version_ever_released' using errcode = 'P0001';
    end if;
    if not old.ever_released and new.ever_released and new.released_at is null then
        raise exception 'version_ever_released' using errcode = 'P0001';
    end if;

    v_withdrawal := old.released_at is not null and new.released_at is null
        and old.withdrawn_at is null and new.withdrawn_at is not null;
    v_rerelease := old.released_at is null and new.released_at is not null
        and old.withdrawn_at is not null and new.withdrawn_at is null;

    if new.released_at is distinct from old.released_at then
        if old.released_at is not null and not v_withdrawal then
            raise exception 'version_released' using errcode = 'P0001';
        end if;
        if old.released_at is null and old.ever_released and not v_rerelease then
            raise exception 'version_released' using errcode = 'P0001';
        end if;
    end if;
    if (new.withdrawn_at, new.withdrawn_by, new.withdraw_reason)
       is distinct from (old.withdrawn_at, old.withdrawn_by, old.withdraw_reason)
       and not v_withdrawal and not v_rerelease then
        raise exception 'version_released' using errcode = 'P0001';
    end if;

    if new.kind is distinct from old.kind or new.number is distinct from old.number
       or new.milestone_id is distinct from old.milestone_id then
        raise exception 'version_identity_fixed' using errcode = 'P0001';
    end if;
    if new.released_at is not null then
        new.ever_released := true;
    end if;
    return new;
end
$$;

-- The item guard of 0019, with "ever released" instead of "released now".
create or replace function app.guard_version_item() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_version app.versions%rowtype;
    v_slot_milestone uuid;
    v_slot_deleted boolean;
    v_purpose text;
begin
    if tg_op in ('UPDATE', 'DELETE') then
        select * into v_version from app.versions where id = old.version_id;
        if v_version.ever_shared or v_version.ever_released then
            raise exception 'version_frozen' using errcode = 'P0001';
        end if;
    end if;
    if tg_op = 'DELETE' then
        return old;
    end if;
    select * into v_version from app.versions where id = new.version_id;
    if v_version.ever_shared or v_version.ever_released then
        raise exception 'version_frozen' using errcode = 'P0001';
    end if;
    select milestone_id, deleted_at is not null into v_slot_milestone, v_slot_deleted
    from app.slots where id = new.slot_id;
    if v_slot_milestone is distinct from v_version.milestone_id then
        raise exception 'slot_milestone_mismatch' using errcode = 'P0001';
    end if;
    if v_slot_deleted then
        raise exception 'slot_not_found' using errcode = 'P0001';
    end if;
    select purpose into v_purpose from app.files where id = new.file_id;
    if v_purpose is distinct from v_version.kind then
        raise exception 'file_purpose_mismatch' using errcode = 'P0001';
    end if;
    return new;
end
$$;

-- 0017's soft delete, with "ever released".
create or replace function app.soft_delete_version(p_version uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
begin
    if v_user is null or app.current_side() is distinct from 'studio' then
        return false;
    end if;
    update app.versions v
    set deleted_at = p_at, deleted_by = v_user, updated_at = p_at
    where v.id = p_version
      and v.studio_id = app.current_studio_id()
      and v.project_id in (select app.visible_project_ids())
      and v.deleted_at is null
      and not v.ever_shared
      and not v.ever_released;
    return found;
end
$$;

-- 0019's slot removal, with "ever released".
create or replace function app.soft_delete_slot(p_slot uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
begin
    if v_user is null or app.current_side() is distinct from 'studio' then
        return false;
    end if;
    update app.slots s
    set deleted_at = p_at, deleted_by = v_user
    where s.id = p_slot
      and s.studio_id = app.current_studio_id()
      and s.project_id in (select app.visible_project_ids())
      and s.deleted_at is null
      and not exists (
          select 1
          from app.version_items vi
          join app.versions v on v.id = vi.version_id
          where vi.slot_id = s.id
            and (v.deleted_at is null or v.ever_shared or v.ever_released)
      );
    return found;
end
$$;

------------------------------------------------------------------------------------------
-- Row-level security
------------------------------------------------------------------------------------------

alter table app.on_behalf_records enable row level security;
alter table app.project_history   enable row level security;
alter table app.on_behalf_records force row level security;
alter table app.project_history   force row level security;

create policy owner_all on app.on_behalf_records as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.project_history   as permissive for all to xp_migrator using (true) with check (true);

-- Both sides read the records of the projects they see (the client's history shows how, when
-- and the note; the client's queries never select `recorded_by`). Only the studio records, as
-- itself, and only for an undecided subject of the project (gate S-2).
create policy app_select on app.on_behalf_records as permissive for select to xp_app
    using (project_id in (select app.visible_project_ids()));
create policy app_insert on app.on_behalf_records as permissive for insert to xp_app
    with check (
        (select app.current_side()) = 'studio'
        and recorded_by = (select app.current_user_id())
        and project_id in (select app.visible_project_ids())
        and (select app.on_behalf_subject_open(project_id, subject_kind, subject_id))
    );

-- History: both sides read their projects' rows. Everyone writes as themself (gate S-3). The
-- studio writes releases and withdrawals, and the decisions it recorded exactly as they stand;
-- a client writes only its own plan confirmation or date-change decision, exactly as it
-- stands, inside the change window its decision paths open.
create policy app_select on app.project_history as permissive for select to xp_app
    using (project_id in (select app.visible_project_ids()));
create policy app_insert on app.project_history as permissive for insert to xp_app
    with check (
        project_id in (select app.visible_project_ids())
        and actor_id = (select app.current_user_id())
        and (
            (
                (select app.current_side()) = 'studio'
                and actor_side = 'studio'
                and (kind in ('finals_released', 'finals_withdrawn')
                     or (select app.history_matches_decision(kind, project_id, subject_id,
                                                             on_behalf_id, actor_id)))
            )
            or (
                (select app.current_side()) = 'client'
                and (select app.change_window_open())
                and actor_side = 'client'
                and on_behalf_id is null
                and kind in ('plan_confirmed', 'date_change_approved', 'date_change_declined')
                and (select app.history_matches_decision(kind, project_id, subject_id, null,
                                                         actor_id))
            )
        )
    );

grant select on app.on_behalf_records to xp_app;
grant insert (id, studio_id, project_id, subject_kind, subject_id, via, agreed_on, note,
              recorded_by, recorded_at)
    on app.on_behalf_records to xp_app;
grant select on app.project_history to xp_app;
grant insert (id, studio_id, project_id, kind, at, happened_on, actor_side, actor_id,
              on_behalf_id, subject_id, facts)
    on app.project_history to xp_app;

------------------------------------------------------------------------------------------
-- 5. Grants and data
------------------------------------------------------------------------------------------

-- D2: existing studios' built-in Lead and Admin record client decisions (re-seeding never tops
-- up Lead). D13: built-in Artist and Freelancer upload finals. Custom roles are not touched.
insert into app.role_capabilities (role_id, studio_id, cap_key)
select r.id, r.studio_id, 'client_decision.record'
from app.roles r
where r.is_builtin and r.builtin_key in ('admin', 'lead')
on conflict (role_id, cap_key) do nothing;

insert into app.role_capabilities (role_id, studio_id, cap_key)
select r.id, r.studio_id, 'final.upload'
from app.roles r
where r.is_builtin and r.builtin_key in ('artist', 'freelancer')
on conflict (role_id, cap_key) do nothing;

-- D14: EXR files uploaded before the ACES default were rendered with the standard view.
update app.files set exr_view = 'standard' where source_format = 'exr' and exr_view is null;

-- D10: history starts complete. Every decision before 0021 was the client's own.
insert into app.project_history
    (studio_id, project_id, kind, at, happened_on, actor_side, actor_id, subject_id, facts)
select s.studio_id, s.project_id, 'plan_confirmed', s.confirmed_at,
       (s.confirmed_at at time zone 'Asia/Kolkata')::date, 'client', s.confirmed_by, s.id,
       jsonb_build_object('version', s.version, 'actor_name', u.display_name)
from app.plan_snapshots s
left join app.users u on u.id = s.confirmed_by
where s.confirmed_at is not null;

insert into app.project_history
    (studio_id, project_id, kind, at, happened_on, actor_side, actor_id, subject_id, facts)
select r.studio_id, r.project_id,
       case r.status when 'approved' then 'date_change_approved' else 'date_change_declined' end,
       r.decided_at, (r.decided_at at time zone 'Asia/Kolkata')::date, 'client', r.decided_by,
       r.id,
       jsonb_build_object('change_kind', r.kind, 'milestone_name', r.milestone_name,
                          'from', r.from_date, 'to', r.to_date, 'reason', r.reason,
                          'actor_name', u.display_name)
from app.date_change_requests r
left join app.users u on u.id = r.decided_by
where r.status in ('approved', 'declined') and r.decided_at is not null;

insert into app.project_history
    (studio_id, project_id, kind, at, happened_on, actor_side, actor_id, subject_id, facts)
select v.studio_id, v.project_id, 'finals_released', v.released_at,
       (v.released_at at time zone 'Asia/Kolkata')::date, 'studio', v.released_by, v.id,
       jsonb_build_object('client_number', v.client_number, 'label', v.label)
from app.versions v
where v.released_at is not null;
