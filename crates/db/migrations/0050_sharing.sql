-- The team runs itself, slice 4: artists share, and every share waits 5 minutes (owner, 3 Dec 2026).
--
--  1. `projects.share_by`, `projects.qc_required`: the two choices per project.
--  2. `app.may_share_review`: THE rule of who shares a review version (D11, D12). The API asks it and
--     so does the policy of the table below. The role capabilities do not change: taking back,
--     finals, stopping uploads and discarding a client's unsent comments stay with `version.share`.
--     The policies and triggers of `app.versions`, `comments` and `milestones` never asked for
--     `version.share` (they ask for a studio person who sees the project), so the unchanged share
--     writer works as the artist and nothing there is widened.
--  3. `app.pending_shares`: a share that was pressed and has not reached the client. Only the studio
--     reads it; nothing the client can read changes before it is carried out.
--  4. What the runner in the API needs without a user of its own: `due_shares`, `claim_share`,
--     `fail_share`. Who, when and whether is asked again as the person who pressed.
--
-- No function is redefined. `app.notify_audit_actions` is left alone on purpose (0049 has it):
-- `version.share_failed` has its own trigger onto the same `app.notify_from_audit`.

alter table app.projects
    add column share_by text not null default 'artist' check (share_by in ('artist', 'lead')),
    add column qc_required boolean not null default false;
grant update (share_by, qc_required) on app.projects to xp_app;

-- `version.share` on the project; or, while its artists share, someone who may upload versions
-- there, is on the project, is not a freelancer, and made this review version or uploaded a file
-- to it (a file carried over from an earlier version is not one).
create function app.may_share_review(p_version uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce(app.current_side() = 'studio', false) and exists (
        select 1
        from app.versions v
        join app.projects p on p.id = v.project_id
        where v.id = p_version
          and v.studio_id = app.current_studio_id()
          and v.project_id in (select app.visible_project_ids())
          and v.deleted_at is null
          and (app.current_user_has_project_cap(v.project_id, 'version.share')
               or (p.share_by = 'artist'
                   and v.kind = 'review'
                   and app.current_user_has_project_cap(v.project_id, 'version.upload')
                   and exists (select 1 from app.project_members pm
                               where pm.project_id = v.project_id and pm.role_id is null
                                 and pm.user_id = app.current_user_id() and pm.status = 'active')
                   and exists (select 1 from app.studio_memberships m
                               where m.user_id = app.current_user_id() and not m.is_freelancer)
                   and (v.created_by = app.current_user_id()
                        or exists (select 1 from app.version_items vi
                                   join app.files f on f.id = vi.file_id
                                   where vi.version_id = v.id
                                     and vi.carried_from_version_id is null
                                     and f.uploaded_by = app.current_user_id())))))
$$;

create table app.pending_shares (
    version_id     uuid primary key,
    studio_id      uuid not null references app.studios (id),
    project_id     uuid not null,
    milestone_id   uuid not null unique,
    asked_by       uuid not null,
    asked_at       timestamptz not null,
    due_at         timestamptz not null,
    -- Confirmed by a holder of version.share only (RACE-3).
    discard_drafts boolean not null default false,
    -- Why it goes without QC, when the project wants one.
    reason         text null check (char_length(reason) between 1 and 300),
    foreign key (version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete restrict,
    foreign key (asked_by, studio_id) references app.users (id, studio_id),
    check (due_at >= asked_at)
);
create index pending_shares_due_idx on app.pending_shares (due_at);
create index pending_shares_project_idx on app.pending_shares (project_id);

alter table app.pending_shares enable row level security;
alter table app.pending_shares force row level security;
create policy owner_all on app.pending_shares as permissive for all to xp_migrator
    using (true) with check (true);
-- The daily summary is the Lead's home.
create policy notifier_select on app.pending_shares as permissive for select to xp_notifier
    using (true);
create policy app_select on app.pending_shares as permissive for select to xp_app
    using ((select app.current_side()) = 'studio'
           and project_id in (select app.visible_project_ids()));
create policy app_insert on app.pending_shares as permissive for insert to xp_app
    with check (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and asked_by = (select app.current_user_id())
        and (select app.may_share_review(version_id))
        and exists (select 1 from app.versions v
                    where v.id = version_id and v.kind = 'review'
                      and v.milestone_id = pending_shares.milestone_id)
        and ((not discard_drafts and reason is null)
             or (select app.current_user_has_project_cap(project_id, 'version.share'))));
create policy app_delete on app.pending_shares as permissive for delete to xp_app
    using ((select app.current_side()) = 'studio'
           and project_id in (select app.visible_project_ids())
           and (asked_by = (select app.current_user_id())
                or (select app.current_user_has_project_cap(project_id, 'version.share'))));
grant select, insert, delete on app.pending_shares to xp_app;
grant select on app.pending_shares to xp_notifier;

-- What the client will get is what was shared: while it waits, the version and its items do not
-- change. The runner deletes the row first. (The API answers `422 version_share_pending`.)
create function app.guard_share_pending() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_ids uuid[];
begin
    if tg_table_name = 'versions' then
        v_ids := array[old.id];
    elsif tg_op = 'INSERT' then
        v_ids := array[new.version_id];
    elsif tg_op = 'DELETE' then
        v_ids := array[old.version_id];
    else
        v_ids := array[old.version_id, new.version_id];
    end if;
    if exists (select 1 from app.pending_shares s where s.version_id = any(v_ids)) then
        raise exception 'version_share_pending' using errcode = 'P0001';
    end if;
    if tg_op = 'DELETE' then
        return old;
    end if;
    return new;
end
$$;
create trigger versions_share_pending before update on app.versions
    for each row execute function app.guard_share_pending();
create trigger version_items_share_pending before insert or update or delete on app.version_items
    for each row execute function app.guard_share_pending();

------------------------------------------------------------------------------------------
-- The runner (no user: `app.user_id` is not set)
------------------------------------------------------------------------------------------

create function app.due_shares(p_at timestamptz) returns setof uuid
language plpgsql stable security definer
set search_path = app, pg_temp
as $$
begin
    if app.current_user_id() is not null then
        raise exception 'not_allowed' using errcode = '42501';
    end if;
    return query select s.version_id from app.pending_shares s
                 where s.due_at <= p_at order by s.due_at, s.version_id limit 50;
end
$$;

-- One due share for this transaction: the project lock first, like every writer, then the row.
-- Nothing when somebody else has either of them: the next run asks again, so no run ever waits
-- while it holds something. Nothing when it was undone meanwhile.
create function app.claim_share(p_version uuid, p_at timestamptz) returns setof app.pending_shares
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_project uuid;
begin
    if app.current_user_id() is not null then
        raise exception 'not_allowed' using errcode = '42501';
    end if;
    select s.project_id into v_project from app.pending_shares s where s.version_id = p_version;
    if not found then
        return;
    end if;
    perform 1 from app.projects p where p.id = v_project for no key update skip locked;
    if not found then
        return;
    end if;
    return query select s.* from app.pending_shares s
                 where s.version_id = p_version and s.due_at <= p_at
                 for update skip locked;
end
$$;

-- The share was refused when its time came: the row goes and the history says why. By nobody: the
-- person who pressed may be gone. The notice follows from the audit entry.
create function app.fail_share(p_version uuid, p_code text, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    s app.pending_shares;
begin
    if app.current_user_id() is not null then
        raise exception 'not_allowed' using errcode = '42501';
    end if;
    delete from app.pending_shares x where x.version_id = p_version returning * into s;
    if not found then
        return false;
    end if;
    insert into app.audit_events
        (studio_id, actor_user_id, action, target_type, target_id, data, at)
    values (s.studio_id, null, 'version.share_failed', 'version', s.version_id,
            jsonb_build_object('project', s.project_id, 'milestone', s.milestone_id,
                               'asked_by', s.asked_by, 'code', p_code,
                               'before', jsonb_build_object('due_at', s.due_at),
                               'after', null), p_at);
    return true;
end
$$;

create trigger audit_events_notify_share_failed after insert on app.audit_events
    for each row when (new.action = 'version.share_failed')
    execute function app.notify_from_audit();

------------------------------------------------------------------------------------------
-- Personal data (db::privacy::FORGET_HOOKS): the reason is free text
------------------------------------------------------------------------------------------

-- Before the anonymisation: what the person wrote goes, and their name and contacts in what others
-- wrote, like the questions about a plan (0045).
create function app.share_forget_person(p_user uuid, p_at timestamptz) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_rules app.privacy_rules_t;
    v_projects uuid[];
begin
    if not app.current_user_has_studio_cap('users.manage') then
        raise exception 'privacy erasure needs users.manage' using errcode = '42501';
    end if;
    update app.pending_shares s set reason = app.privacy_redaction_text(p_at)
    where s.studio_id = app.current_studio_id() and s.asked_by = p_user and s.reason is not null;
    v_rules := app.privacy_rules(p_user);
    if v_rules.probe is null then
        return;
    end if;
    v_projects := app.privacy_projects_of(p_user);
    update app.pending_shares s
    set reason = app.privacy_clip(
        app.privacy_scrub_text(s.reason, v_rules, s.project_id = any(v_projects)), 300)
    where s.studio_id = app.current_studio_id() and s.asked_by <> p_user
      and s.reason ~* v_rules.probe;
end
$$;

revoke all on function app.may_share_review(uuid) from public;
revoke all on function app.guard_share_pending() from public;
revoke all on function app.due_shares(timestamptz) from public;
revoke all on function app.claim_share(uuid, timestamptz) from public;
revoke all on function app.fail_share(uuid, text, timestamptz) from public;
revoke all on function app.share_forget_person(uuid, timestamptz) from public;
grant execute on function app.may_share_review(uuid) to xp_app;
grant execute on function app.guard_share_pending() to xp_app, xp_worker;
grant execute on function app.due_shares(timestamptz) to xp_app;
grant execute on function app.claim_share(uuid, timestamptz) to xp_app;
grant execute on function app.fail_share(uuid, text, timestamptz) to xp_app;
grant execute on function app.share_forget_person(uuid, timestamptz) to xp_app;
