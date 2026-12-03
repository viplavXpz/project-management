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
--     `fail_share`, `share_attempt_failed`. Who, when and whether is asked again as the person who pressed.
--
--  5. A waiting share keeps the guest who pressed it on the project; live hints for the studio.
--
-- Redefined from their latest definitions (0049): `app.guest_has_review_work`, `app.live_query`.
-- `app.notify_audit_actions` is left alone: `version.share_failed` has its own trigger onto the same
-- `app.notify_from_audit`.

alter table app.projects
    add column share_by text not null default 'artist' check (share_by in ('artist', 'lead')),
    add column qc_required boolean not null default false;
grant update (share_by, qc_required) on app.projects to xp_app;

-- D12: whatever their role holds, a freelancer does not share with clients.
create function app.current_user_is_freelancer() returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (select 1 from app.studio_memberships m
                   where m.user_id = app.current_user_id() and m.is_freelancer)
$$;

-- Whether `p_user` may share `p_version` as an artist (D11), whatever the project's setting: an
-- active full-time person on the project whose role uploads versions, for a review version that was
-- not taken back from the client, that they made or uploaded a file to (a file carried over from an earlier
-- version is not one), or that only freelancers made and uploaded to: nobody of them may. A guest
-- shares what they made, never a freelancer's. Whether somebody is a freelancer is read as it is
-- now, not as it was when the work was made. Runs as the caller: the Lead's home and the daily
-- summary ask it for other people.
create function app.artist_may_share(p_version uuid, p_user uuid) returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select exists (
        select 1
        from app.versions v
        join app.users u on u.id = p_user and u.studio_id = v.studio_id
        join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
        join app.role_capabilities rc on rc.role_id = m.role_id and rc.cap_key = 'version.upload'
        join app.project_members pm on pm.project_id = v.project_id and pm.user_id = u.id
         and pm.role_id is null and pm.status = 'active'
        cross join lateral (
            select array_agg(x.maker) as ids
            from (select v.created_by as maker
                  union
                  select f.uploaded_by from app.version_items vi join app.files f on f.id = vi.file_id
                  where vi.version_id = v.id and vi.carried_from_version_id is null) x) makers
        where v.id = p_version and v.kind = 'review' and v.deleted_at is null
          -- Not one that was taken back. (While the client has it, sharing is `already_shared`.)
          and not (v.ever_shared and v.visibility = 'internal')
          and u.side = 'studio' and u.status = 'active' and not m.is_freelancer
          and (p_user = any(makers.ids)
               or (not pm.guest
                   and not exists (select 1 from unnest(makers.ids) as maker(id)
                                   where not exists (select 1 from app.studio_memberships fm
                                                     where fm.user_id = maker.id
                                                       and fm.is_freelancer)))))
$$;

-- `version.share` on the project, or an artist while the project's artists share. A version that was
-- taken back from the client goes to them again only with `version.share`.
create function app.may_share_review(p_version uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce(app.current_side() = 'studio', false)
       and not app.current_user_is_freelancer()
       and exists (
        select 1
        from app.versions v
        join app.projects p on p.id = v.project_id
        where v.id = p_version
          and v.studio_id = app.current_studio_id()
          and v.project_id in (select app.visible_project_ids())
          and v.deleted_at is null
          and (app.current_user_has_project_cap(v.project_id, 'version.share')
               or (p.share_by = 'artist'
                   and app.artist_may_share(v.id, app.current_user_id()))))
$$;

-- Of `p_versions`, those no artist can share: the Lead's home has a row for them also where the
-- artists share. Somebody who holds `version.share` is not an artist here, nor is a guest who
-- did not make this version (one who did can share it). Runs as the caller.
create function app.not_for_artists(p_versions uuid[]) returns setof uuid
language sql stable
set search_path = app, pg_temp
as $$
    select v.id from app.versions v
    where v.id = any(p_versions)
      and not exists (
          select 1 from app.project_members pm
          join app.studio_memberships m on m.user_id = pm.user_id
          where pm.project_id = v.project_id and pm.role_id is null and pm.status = 'active'
            -- A guest counts only for a draft they made: artist_may_share says so (a guest never
            -- shares what only others made).
            and not exists (select 1 from app.role_capabilities rc
                            where rc.role_id = m.role_id and rc.cap_key = 'version.share')
            and app.artist_may_share(v.id, pm.user_id))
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
    -- The first attempt that ended in an error (not in a refusal): given up 15 minutes later.
    first_failed_at timestamptz null,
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
           and not (select app.current_user_is_freelancer())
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

-- Those that failed before come last: they never keep the others waiting.
create function app.due_shares(p_at timestamptz) returns setof uuid
language plpgsql stable security definer
set search_path = app, pg_temp
as $$
begin
    if app.current_user_id() is not null then
        raise exception 'not_allowed' using errcode = '42501';
    end if;
    return query select s.version_id from app.pending_shares s
                 where s.due_at <= p_at
                 order by s.first_failed_at is not null, s.due_at, s.version_id limit 50;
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
                               'after', null),
            -- After everything else of the project, like every other entry (0039).
            greatest(p_at, (select max(a.at) from app.audit_events a
                            where a.studio_id = s.studio_id and a.project_id = s.project_id)));
    return true;
end
$$;

-- An attempt ended in an error. 15 minutes after the first one that did, the share is given up and
-- said like any refusal. True when it was.
create function app.share_attempt_failed(p_version uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_first timestamptz;
begin
    if app.current_user_id() is not null then
        raise exception 'not_allowed' using errcode = '42501';
    end if;
    update app.pending_shares s set first_failed_at = coalesce(s.first_failed_at, p_at)
    where s.version_id = p_version
    returning s.first_failed_at into v_first;
    if not found or p_at < v_first + interval '15 minutes' then
        return false;
    end if;
    return app.fail_share(p_version, 'refused', p_at);
end
$$;

create trigger audit_events_notify_share_failed after insert on app.audit_events
    for each row when (new.action = 'version.share_failed')
    execute function app.notify_from_audit();

------------------------------------------------------------------------------------------
-- Guests and live hints
------------------------------------------------------------------------------------------

-- 0049's rule with the shares that wait. Runs as the caller.
create or replace function app.guest_has_review_work(p_project uuid, p_user uuid) returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select exists (
        select 1 from app.comment_assignments a
        join app.comments c on c.id = a.comment_id
        where a.project_id = p_project and a.assignee_id = p_user
          and c.deleted_at is null and c.status in ('open', 'in_progress', 'reopened', 'addressed'))
        or exists (
        select 1 from app.qc_requests q
        where q.project_id = p_project and q.checker_id = p_user and q.state = 'asked')
        or exists (
        select 1 from app.pending_shares s
        where s.project_id = p_project and s.asked_by = p_user)
$$;

-- 0049's hints with `pending_shares`: the studio's version pages, never a client.
create or replace function app.live_query(p_table text) returns text
language sql immutable
as $$
    select case p_table
        when 'comments' then
            'select studio_id, project_id, app.live_comment_audience(side, status), null::uuid, ''comments'', version_id from {r}'
        when 'conflict_flags' then
            'select r.studio_id, r.project_id, case when r.side = ''studio'' then ''studio''
                    when exists (select 1 from app.comments c
                                 where c.id in (r.comment_a, r.comment_b) and c.status = ''pending'')
                    then ''client'' else ''both'' end,
                    null::uuid, ''comments'', r.milestone_id from {r} r'
        when 'comment_addresses' then
            'select r.studio_id, r.project_id,
                    coalesce((select app.live_comment_audience(c.side, c.status)
                              from app.comments c where c.id = r.comment_id), ''studio''),
                    null::uuid, ''comments'', r.version_id from {r} r'
        when 'comment_snapshots' then
            'select studio_id, project_id, ''studio'', null::uuid, ''comments'', null::uuid from {r}'
        when 'comment_assignments' then
            'select studio_id, project_id, ''studio'', null::uuid, ''comments'', null::uuid from {r}
             union all
             select studio_id, project_id, ''user'', assignee_id, ''work'', null::uuid from {r}'
        when 'comment_disputes' then
            'select r.studio_id, r.project_id, app.live_comment_audience(c.side, c.status), null::uuid, ''comments'', c.version_id
             from {r} r join app.comments c on c.id = r.comment_id'
        when 'comment_done' then
            'select studio_id, project_id, ''studio'', null::uuid, ''comments'', null::uuid from {r}
             union all
             select r.studio_id, r.project_id, ''user'', a.assignee_id, ''work'', null::uuid
             from {r} r join app.comment_assignments a on a.comment_id = r.comment_id'
        when 'qc_requests' then
            'select studio_id, project_id, ''studio'', null::uuid, ''versions'', version_id from {r}
             union all
             select studio_id, project_id, ''user'', checker_id, ''work'', null::uuid from {r}'
        when 'pending_shares' then
            'select studio_id, project_id, ''studio'', null::uuid, ''versions'', version_id from {r}'
        when 'versions' then
            'select studio_id, project_id,
                    case when visibility = ''shared'' or released_at is not null then ''both'' else ''studio'' end,
                    null::uuid, ''versions'', id from {r}'
        when 'version_items' then
            'select studio_id, project_id, app.live_version_audience(version_id), null::uuid, ''versions'', version_id from {r}'
        when 'files' then
            'select studio_id, project_id, app.live_file_audience(id), null::uuid, ''versions'', null::uuid from {r}'
        when 'renditions' then
            'select studio_id, project_id, app.live_file_audience(file_id), null::uuid, ''versions'', null::uuid from {r}'
        when 'milestones' then
            'select studio_id, project_id, case when kind = ''internal'' then ''studio'' else ''both'' end,
                    null::uuid, ''planning'', id from {r}'
        when 'tasks' then
            'select studio_id, project_id, ''studio'', null::uuid, ''planning'', milestone_id from {r}
             union all
             select studio_id, project_id, ''user'', assignee_user_id, ''work'', null::uuid from {r}
             where assignee_user_id is not null'
        when 'milestone_assignees' then
            'select studio_id, project_id, ''studio'', null::uuid, ''planning'', milestone_id from {r}
             union all
             select studio_id, project_id, ''user'', user_id, ''work'', null::uuid from {r}'
        when 'client_delay_flags' then
            'select studio_id, project_id, ''studio'', null::uuid, ''planning'', milestone_id from {r}'
        when 'rounds' then
            'select studio_id, project_id, ''both'', null::uuid, ''review'', version_id from {r}'
        when 'round_additions' then
            'select r.studio_id, r.project_id, ''both'', null::uuid, ''review'', x.version_id
             from {r} r join app.rounds x on x.id = r.round_id'
        when 'approvals' then
            'select studio_id, project_id, ''both'', null::uuid, ''review'', version_id from {r}'
        when 'approval_requests' then
            'select studio_id, project_id, ''both'', null::uuid, ''review'', null::uuid from {r}'
        when 'plan_snapshots' then
            'select studio_id, project_id, ''both'', null::uuid, ''planning'', null::uuid from {r}'
        when 'date_change_requests' then
            'select studio_id, project_id, ''both'', null::uuid, ''planning'', milestone_id from {r}'
        when 'project_history' then
            'select studio_id, project_id, ''both'', null::uuid, ''history'', id from {r}'
        when 'studio_notes' then
            'select studio_id, project_id, ''both'', null::uuid, ''project'', null::uuid from {r}'
        when 'projects' then
            'select studio_id, id, ''both'', null::uuid, ''project'', null::uuid from {r}'
        when 'notifications' then
            'select studio_id, project_id, ''user'', user_id, ''notices'', null::uuid from {r}'
        when 'project_members' then
            'select studio_id, project_id, ''user'', user_id, ''access'', null::uuid from {r}'
        when 'studio_memberships' then
            'select studio_id, null::uuid, ''user'', user_id, ''access'', null::uuid from {r}'
        when 'users' then
            'select studio_id, null::uuid, ''user'', id, ''access'', null::uuid from {r}'
        when 'roles' then
            'select m.studio_id, null::uuid, ''user'', m.user_id, ''access'', null::uuid
             from {r} r join app.studio_memberships m on m.role_id = r.id
             union all
             select pm.studio_id, pm.project_id, ''user'', pm.user_id, ''access'', null::uuid
             from {r} r join app.project_members pm on pm.role_id = r.id and pm.status = ''active'''
        when 'role_capabilities' then
            'select m.studio_id, null::uuid, ''user'', m.user_id, ''access'', null::uuid
             from {r} r join app.studio_memberships m on m.role_id = r.role_id
             union all
             select pm.studio_id, pm.project_id, ''user'', pm.user_id, ''access'', null::uuid
             from {r} r join app.project_members pm on pm.role_id = r.role_id and pm.status = ''active'''
        end
$$;

create trigger pending_shares_live_ins after insert on app.pending_shares
    referencing new table as new_rows
    for each statement execute function app.live_capture();
create trigger pending_shares_live_del after delete on app.pending_shares
    referencing old table as old_rows
    for each statement execute function app.live_capture();

------------------------------------------------------------------------------------------
-- Personal data (db::privacy::FORGET_HOOKS): the reason is free text
------------------------------------------------------------------------------------------

-- What the person wrote goes, here and in the history. On the update of the person itself, so every
-- replay of the erasures (`app.privacy_reapply` after a restore) does it again.
create function app.forget_share_reasons() returns trigger
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_removed text := app.privacy_redaction_text(new.erased_at);
begin
    update app.pending_shares s set reason = v_removed
    where s.studio_id = new.studio_id and s.asked_by = new.id
      and s.reason is distinct from v_removed and s.reason is not null;
    update app.audit_events a
    set data = jsonb_set(a.data, '{without_qc_reason}', to_jsonb(v_removed))
    where a.studio_id = new.studio_id and a.actor_user_id = new.id
      and a.action = 'version.share_requested'
      and a.data ->> 'without_qc_reason' is not null
      and a.data ->> 'without_qc_reason' <> v_removed;
    return null;
end
$$;
create trigger users_forget_share_reasons after update of erased_at on app.users
    for each row when (new.erased_at is not null)
    execute function app.forget_share_reasons();

-- Before the anonymisation: their name and contacts in what others wrote, like the questions about
-- a plan (0045).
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

revoke all on function app.current_user_is_freelancer() from public;
revoke all on function app.artist_may_share(uuid, uuid) from public;
revoke all on function app.not_for_artists(uuid[]) from public;
revoke all on function app.share_attempt_failed(uuid, timestamptz) from public;
revoke all on function app.forget_share_reasons() from public;
revoke all on function app.may_share_review(uuid) from public;
revoke all on function app.guard_share_pending() from public;
revoke all on function app.due_shares(timestamptz) from public;
revoke all on function app.claim_share(uuid, timestamptz) from public;
revoke all on function app.fail_share(uuid, text, timestamptz) from public;
revoke all on function app.share_forget_person(uuid, timestamptz) from public;
grant execute on function app.current_user_is_freelancer() to xp_app;
grant execute on function app.artist_may_share(uuid, uuid) to xp_app, xp_notifier;
grant execute on function app.not_for_artists(uuid[]) to xp_app, xp_notifier;
grant execute on function app.forget_share_reasons() to xp_app;
grant execute on function app.share_attempt_failed(uuid, timestamptz) to xp_app;
grant execute on function app.may_share_review(uuid) to xp_app;
grant execute on function app.guard_share_pending() to xp_app, xp_worker;
grant execute on function app.due_shares(timestamptz) to xp_app;
grant execute on function app.claim_share(uuid, timestamptz) to xp_app;
grant execute on function app.fail_share(uuid, text, timestamptz) to xp_app;
grant execute on function app.share_forget_person(uuid, timestamptz) to xp_app;
