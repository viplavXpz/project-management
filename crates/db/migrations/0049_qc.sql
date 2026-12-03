-- The team runs itself, slice 3: QC by a colleague (owner, 3 Dec 2026).
--
--  1. `app.qc_requests`: one person asks a colleague to check a draft; the colleague says "passed"
--     or "needs work". Studio only. What is wrong is said in the studio comments there are already
--     (D9), so nothing new has to be hidden from a client.
--  2. What ends a request without an answer, in triggers so that no writer can forget it: changed
--     files (`reset`, also of one that passed or needs work), a version that is shared or deleted and a project that
--     is archived (`reset` of an open one), a checker who cannot work there any more (`withdrawn`).
--  3. An open request keeps a guest on the project: `app.guest_has_review_work`.
--  4. Live hints, notices, privacy.
--
-- Redefined from their latest definitions: `app.guest_has_review_work`,
-- `app.notify_audit_actions` and `app.notify_forget_core` (all three 0048), `app.live_query` (0043),
-- `app.privacy_projects_of` (0038).

------------------------------------------------------------------------------------------
-- 1. Requests
------------------------------------------------------------------------------------------

create table app.qc_requests (
    id          uuid primary key default uuidv7(),
    studio_id   uuid not null references app.studios (id),
    project_id  uuid not null,
    version_id  uuid not null,
    asked_by    uuid not null,
    checker_id  uuid not null,
    look_at     text null check (look_at is null or char_length(look_at) between 1 and 300),
    state       text not null default 'asked'
                check (state in ('asked', 'passed', 'needs_work', 'withdrawn', 'reset')),
    asked_at    timestamptz not null,
    -- When it was answered, or ended without an answer.
    answered_at timestamptz null,
    foreign key (version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete restrict,
    foreign key (asked_by, studio_id) references app.users (id, studio_id),
    foreign key (checker_id, studio_id) references app.users (id, studio_id),
    unique (id, studio_id),
    check (asked_by <> checker_id),
    check ((state = 'asked') = (answered_at is null))
);
create unique index qc_requests_open_key on app.qc_requests (version_id) where state = 'asked';
create index qc_requests_version_idx on app.qc_requests (version_id, asked_at);
create index qc_requests_project_idx on app.qc_requests (project_id, asked_at);
create index qc_requests_checker_idx on app.qc_requests (checker_id);
create index qc_requests_asked_by_idx on app.qc_requests (asked_by);

alter table app.qc_requests enable row level security;
alter table app.qc_requests force row level security;
create policy owner_all on app.qc_requests as permissive for all to xp_migrator using (true) with check (true);
create policy notifier_select on app.qc_requests as permissive for select to xp_notifier using (true);
create policy app_select on app.qc_requests as permissive for select to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
create policy app_insert on app.qc_requests as permissive for insert to xp_app
    with check (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and asked_by = (select app.current_user_id())
        and state = 'asked'
    );
-- Only an open request changes, and only its checker answers it.
create policy app_update on app.qc_requests as permissive for update to xp_app
    using (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and state = 'asked'
    )
    with check (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and (state = 'withdrawn'
             or (state in ('passed', 'needs_work') and checker_id = (select app.current_user_id())))
    );
grant select on app.qc_requests to xp_app, xp_notifier;
grant insert (id, studio_id, project_id, version_id, asked_by, checker_id, look_at, asked_at)
    on app.qc_requests to xp_app;
grant update (state, answered_at) on app.qc_requests to xp_app;
create trigger qc_requests_archived_guard before insert or update or delete on app.qc_requests
    for each row execute function app.refuse_when_archived('project_id');

------------------------------------------------------------------------------------------
-- 2. What ends a request without an answer
------------------------------------------------------------------------------------------

-- 0048's rule with open QC requests. Runs as the caller.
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
$$;

-- Whether `p_user` can check on `p_project`: be given work there, open a draft and write a studio
-- comment on it (`able` in db/src/qc.rs). Runs as the caller.
create function app.can_check(p_project uuid, p_user uuid, p_today date) returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select app.can_have_work(p_project, p_user, p_today)
       and (select count(*) from app.studio_memberships m
            join app.role_capabilities rc on rc.role_id = m.role_id
            where m.user_id = p_user
              and rc.cap_key in ('project.view', 'version.view_internal', 'comment.create')) = 3
$$;

-- The time of the write that is under way: what `db::history::after_lock` answered it, which a
-- trigger cannot be told otherwise. A writer that took no such time gets the server's clock.
create function app.write_time() returns timestamptz
language sql stable
set search_path = app, pg_temp
as $$
    select coalesce(nullif(current_setting('app.write_at', true), '')::timestamptz, now())
$$;

-- End one request as `reset` or `withdrawn`, with its audit entry (which is also the notice's
-- source). A guest who has nothing else left loses the access with it. Where the caller is nobody
-- (the notifier), or the guest themself (who is still writing, a share for one), or the guest can
-- still take back a hand-over, app.release_spent_guests ends it on its next run. For the triggers below.
create function app.end_qc(p_id uuid, p_state text, p_reason text, p_at timestamptz) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    q app.qc_requests;
begin
    select r.* into q from app.qc_requests r
    where r.id = p_id and r.state in ('asked', 'passed', 'needs_work') for update;
    if not found then
        return;
    end if;
    update app.qc_requests r
    set state = p_state, answered_at = greatest(p_at, r.asked_at)
    where r.id = p_id;
    insert into app.audit_events
        (studio_id, actor_user_id, action, target_type, target_id, data, at)
    values (q.studio_id, app.current_user_id(), 'qc.' || p_state, 'qc_request', q.id,
            jsonb_build_object('project', q.project_id, 'version', q.version_id,
                               'checker', q.checker_id, 'reason', p_reason,
                               'before', jsonb_build_object('state', q.state),
                               'after', jsonb_build_object('state', p_state)), p_at);
    if q.state = 'asked' and p_state = 'reset' and app.current_user_id() <> q.checker_id
       and coalesce(app.current_side() = 'studio', false)
       and q.project_id in (select app.visible_project_ids())
       and not app.hand_over_undo_open(q.project_id, q.checker_id, p_at) then
        perform app.release_spent_guests(p_at, q.project_id, q.checker_id);
    end if;
end
$$;

-- The files of a version changed: what was checked, passed or not, is not what is there.
create function app.qc_items_changed() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
begin
    if tg_op = 'UPDATE' and (new.version_id, new.slot_id, new.file_id)
                            is not distinct from (old.version_id, old.slot_id, old.file_id) then
        return null;
    end if;
    for v_id in
        select q.id from app.qc_requests q
        where q.version_id in (case when tg_op <> 'INSERT' then old.version_id end,
                               case when tg_op <> 'DELETE' then new.version_id end)
          and q.state in ('asked', 'passed', 'needs_work') order by q.id
    loop
        perform app.end_qc(v_id, 'reset', 'files_changed', app.write_time());
    end loop;
    return null;
end
$$;
create trigger version_items_qc after insert or update or delete on app.version_items
    for each row execute function app.qc_items_changed();

-- Another colour view of an EXR is another picture: the same for every version that holds the file.
create function app.qc_file_view_changed() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
begin
    for v_id in
        select q.id from app.qc_requests q
        where q.version_id in (select vi.version_id from app.version_items vi
                               where vi.file_id = new.id)
          and q.state in ('asked', 'passed', 'needs_work') order by q.id
    loop
        perform app.end_qc(v_id, 'reset', 'files_changed', app.write_time());
    end loop;
    return null;
end
$$;
create trigger files_qc after update of exr_view on app.files
    for each row when (coalesce(old.exr_view, 'standard') <> coalesce(new.exr_view, 'standard'))
    execute function app.qc_file_view_changed();

-- Shared, released or deleted: there is nothing left to wait for. A pass stays with the version.
create function app.qc_version_gone() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
begin
    for v_id in select q.id from app.qc_requests q
                where q.version_id = new.id and q.state = 'asked'
    loop
        perform app.end_qc(v_id, 'reset',
                           case when new.deleted_at is not null then 'deleted' else 'shared' end,
                           app.write_time());
    end loop;
    return null;
end
$$;
create trigger versions_qc after update on app.versions
    for each row when ((old.deleted_at is null and new.deleted_at is not null)
                       or (old.visibility <> 'shared' and new.visibility = 'shared')
                       or (old.released_at is null and new.released_at is not null))
    execute function app.qc_version_gone();

create function app.qc_project_archived() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
begin
    for v_id in select q.id from app.qc_requests q
                where q.project_id = new.id and q.state = 'asked' order by q.id
    loop
        perform app.end_qc(v_id, 'reset', 'archived', new.archived_at);
    end loop;
    return null;
end
$$;
create trigger projects_qc after update on app.projects
    for each row when (old.archived_at is null and new.archived_at is not null)
    execute function app.qc_project_archived();

-- A checker who is deactivated, gets another role, or whose membership of the project ends: the
-- request goes back to the asker, unless the person can still check there (a role that sees every
-- project).
create function app.qc_checker_left() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid;
    v_project uuid;
    v_at timestamptz := app.write_time();
    v_id uuid;
begin
    if tg_table_name = 'users' then
        v_user := new.id;
        v_at := coalesce(new.deactivated_at, v_at);
    else
        v_user := new.user_id;
        if tg_table_name = 'project_members' then
            v_project := new.project_id;
        end if;
    end if;
    for v_id in select q.id from app.qc_requests q
                where q.checker_id = v_user and q.state = 'asked'
                  and (v_project is null or q.project_id = v_project)
                  and not app.can_check(q.project_id, v_user,
                                        (v_at at time zone 'Asia/Kolkata')::date)
                order by q.project_id, q.id
    loop
        perform app.end_qc(v_id, 'withdrawn', 'checker_left', v_at);
    end loop;
    return null;
end
$$;
create trigger users_qc after update on app.users
    for each row when (old.status <> 'deactivated' and new.status = 'deactivated')
    execute function app.qc_checker_left();
create trigger project_members_qc after update on app.project_members
    for each row when (old.status = 'active' and new.status <> 'active' and new.role_id is null)
    execute function app.qc_checker_left();
create trigger studio_memberships_qc after update on app.studio_memberships
    for each row when (old.role_id <> new.role_id)
    execute function app.qc_checker_left();

-- The same for what no write tells of (a freelancer's last day went by) and for a role that was
-- itself changed: the notifier asks once a day. Under each project's lock, in id order, like every writer of
-- several projects. Answers how many requests ended.
create function app.end_stranded_qc(p_at timestamptz) returns int
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_today date := (p_at at time zone 'Asia/Kolkata')::date;
    v_project uuid;
    v_id uuid;
    v_n int := 0;
begin
    if app.current_user_id() is not null then
        raise exception 'not_allowed' using errcode = '42501';
    end if;
    for v_project in
        select distinct q.project_id from app.qc_requests q
        where q.state = 'asked' and not app.can_check(q.project_id, q.checker_id, v_today)
        order by 1
    loop
        perform 1 from app.projects p where p.id = v_project for no key update;
        for v_id in
            select q.id from app.qc_requests q
            where q.project_id = v_project and q.state = 'asked'
              and not app.can_check(q.project_id, q.checker_id, v_today)
            order by q.id
        loop
            perform app.end_qc(v_id, 'withdrawn', 'checker_left', p_at);
            v_n := v_n + 1;
        end loop;
    end loop;
    return v_n;
end
$$;

revoke all on function app.can_check(uuid, uuid, date) from public;
revoke all on function app.write_time() from public;
revoke all on function app.end_qc(uuid, text, text, timestamptz) from public;
revoke all on function app.qc_items_changed() from public;
revoke all on function app.qc_file_view_changed() from public;
revoke all on function app.qc_version_gone() from public;
revoke all on function app.qc_project_archived() from public;
revoke all on function app.qc_checker_left() from public;
revoke all on function app.end_stranded_qc(timestamptz) from public;
grant execute on function app.write_time() to xp_app;
grant execute on function app.end_stranded_qc(timestamptz) to xp_notifier;

------------------------------------------------------------------------------------------
-- 3. Live hints: the studio's version pages, and the checker's My work. Never a client.
------------------------------------------------------------------------------------------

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

create trigger qc_requests_live_ins after insert on app.qc_requests
    referencing new table as new_rows
    for each statement execute function app.live_capture();
create trigger qc_requests_live_upd after update on app.qc_requests
    referencing old table as old_rows new table as new_rows
    for each statement execute function app.live_capture();
create trigger qc_requests_live_del after delete on app.qc_requests
    referencing old table as old_rows
    for each statement execute function app.live_capture();

------------------------------------------------------------------------------------------
-- 4. Notices (= domain::notify::catalogue::AUDIT_ACTIONS)
------------------------------------------------------------------------------------------

create or replace function app.notify_audit_actions() returns text[]
language sql immutable
as $$
    select array[
        'comment.assigned',
        'comments.handed_over',
        'date_change.approved',
        'date_change.declined',
        'date_change.requested',
        'delay_flag.created',
        'extra_round.requested',
        'items.approved',
        'milestone.assigned',
        'milestone.updated',
        'plan.confirmed',
        'plan.sent',
        'qc.answered',
        'qc.requested',
        'qc.reset',
        'qc.withdrawn',
        'round.added',
        'round.not_counted',
        'round.sent',
        'studio_note.posted',
        'task.created',
        'task.updated',
        'version.approved',
        'version.shared'
    ]::text[]
$$;

------------------------------------------------------------------------------------------
-- 5. Privacy: what someone was asked to look at is free text
------------------------------------------------------------------------------------------

create or replace function app.privacy_projects_of(p_user uuid) returns uuid[]
language sql stable
set search_path = app, pg_temp
as $$
    select coalesce(array_agg(distinct x.project), '{}') from (
        select pm.project_id as project from app.project_members pm where pm.user_id = p_user
        union select a.project_id from app.milestone_assignees a where a.user_id = p_user
        union select t.project_id from app.tasks t where t.assignee_user_id = p_user
        union select c.project_id from app.comment_assignments c where c.assignee_id = p_user
        union select c.project_id from app.comments c where p_user in (c.author_id, c.logged_by)
        union select q.project_id from app.qc_requests q where p_user in (q.asked_by, q.checker_id)
        union select p.id from app.projects p where p.contact_user_id = p_user
        union select h.project_id from app.project_history h where h.actor_id = p_user
        union select o.project_id from app.on_behalf_records o where o.recorded_by = p_user
        union select p.id from app.audit_events e
              join app.projects p on p.studio_id = e.studio_id
                   and p.id in (app.notify_try_uuid(e.data ->> 'project'),
                                app.notify_try_uuid(e.data ->> 'project_id'),
                                case when e.target_type = 'project' then e.target_id end)
              where e.actor_user_id = p_user or e.target_id = p_user
                 or e.data ->> 'user' = p_user::text
        union select m.project_id from app.audit_events e
              join app.milestones m on m.studio_id = e.studio_id
                   and e.data -> 'milestones' ? m.id::text
              where e.action = 'user.assignments_removed' and e.target_id = p_user
        union select t.project_id from app.audit_events e
              join app.tasks t on t.studio_id = e.studio_id and e.data -> 'tasks' ? t.id::text
              where e.action = 'user.assignments_removed' and e.target_id = p_user
    ) x where x.project is not null
$$;

create or replace function app.notify_forget_core(p_user uuid, p_at timestamptz) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid;
    v_phone  text;
    v_out    timestamptz;
    v_rules  app.privacy_rules_t;
    v_projects uuid[];
    v_linked uuid[];
    v_removed text := app.privacy_redaction_text(p_at);
    v_inbound uuid[] := '{}';
    v_asked uuid[] := '{}';
    v_passed text[];
begin
    select u.studio_id, u.phone into v_studio, v_phone
    from app.users u where u.id = p_user;
    if not found then
        return;
    end if;
    select f.whatsapp_opted_out_at into v_out from app.notify_profiles f where f.user_id = p_user;
    if v_phone is not null and v_out is not null then
        insert into app.notify_whatsapp_tombstones (studio_id, phone_sha256, at)
        values (v_studio, app.notify_phone_hash(v_phone), p_at)
        on conflict do nothing;
    end if;

    v_rules := app.privacy_rules(p_user);
    v_projects := app.privacy_projects_of(p_user);

    -- Their questions about a plan: the text goes, here and in what was sent on about it.
    select coalesce(array_agg(o.id), '{}') into v_asked
    from app.notify_outbox o
    join app.plan_questions q on q.id = o.subject_id and q.studio_id = o.studio_id
    where o.studio_id = v_studio and o.action = 'plan_question' and q.asked_by = p_user;
    update app.plan_questions q set body = v_removed
    where q.studio_id = v_studio and q.asked_by = p_user and q.body is distinct from v_removed;
    -- What they asked a colleague to look at, the same way (0049).
    select v_asked || coalesce(array_agg(o.id), '{}') into v_asked
    from app.notify_outbox o
    join app.qc_requests q on q.id = o.subject_id and q.studio_id = o.studio_id
    where o.studio_id = v_studio and o.action = 'qc.requested' and q.asked_by = p_user
      and q.look_at is not null;
    -- The notice carries the time of the request, so it is found also when the outbox was pruned.
    update app.notifications n set body = v_removed
    from app.qc_requests q
    where q.studio_id = v_studio and q.asked_by = p_user and q.look_at is not null
      and n.studio_id = v_studio and n.user_id = q.checker_id and n.event = 'qc_requested'
      and n.project_id = q.project_id and n.created_at = q.asked_at
      and n.body is distinct from v_removed;
    update app.qc_requests q set look_at = v_removed
    where q.studio_id = v_studio and q.asked_by = p_user
      and q.look_at is not null and q.look_at is distinct from v_removed;
    if cardinality(v_asked) > 0 then
        update app.notifications n set body = v_removed
        where n.outbox_id = any(v_asked) and n.body is distinct from v_removed;
        update app.notify_sends s
        set status = 'cancelled', cancel_reason = 'privacy', payload = null,
            updated_at = now(), final_at = coalesce(s.final_at, p_at)
        where s.outbox_id = any(v_asked) and s.status in ('held', 'queued');
        -- A message without a payload is never sent, tried again or sent another way: one that is
        -- with the provider at this moment ends there (`finish` of notify/src/deliver.rs).
        update app.notify_sends s set payload = null
        where s.outbox_id = any(v_asked) and s.payload is not null;
    end if;

    -- 0048: the reason of a hand-over they made, gave up or received, in what was said of it. A
    -- notice carries the time of its audit entry, so it is found also when the outbox was pruned.
    select coalesce(array_agg(h.id::text), '{}') into v_passed from app.privacy_hand_overs(p_user) h;
    if cardinality(v_passed) > 0 then
        update app.notify_outbox o set data = jsonb_set(o.data, '{reason}', to_jsonb(v_removed))
        where o.source = 'audit' and o.source_id = any(v_passed) and o.studio_id = v_studio
          and o.data ->> 'reason' is distinct from v_removed;
        update app.notifications n set body = v_removed
        from app.privacy_hand_overs(p_user) h
        where n.studio_id = v_studio and n.project_id = h.project_id and n.created_at = h.at
          and n.event in ('handed_over', 'assigned_to_you') and n.body not in ('', v_removed);
        -- A message may be about several hand-overs: its items name theirs.
        update app.notify_sends s
        set status = case when s.status in ('held', 'queued') then 'cancelled' else s.status end,
            cancel_reason = case when s.status in ('held', 'queued') then 'privacy'
                                 else s.cancel_reason end,
            final_at = case when s.status in ('held', 'queued') then coalesce(s.final_at, p_at)
                            else s.final_at end,
            payload = null,
            batch_items = (select coalesce(jsonb_agg(i.e - 'note' order by i.n), '[]'::jsonb)
                           from jsonb_array_elements(s.batch_items) with ordinality i(e, n)),
            updated_at = now()
        where s.studio_id = v_studio and s.event = 'assigned_to_you'
          and exists (select 1 from jsonb_array_elements(s.batch_items) e
                      where e ->> 'hand_over' = any(v_passed) and e ? 'note');
    end if;

    -- The person's inbound WhatsApp replies and everything forwarded from them.
    if v_phone is not null then
        select coalesce(array_agg(o.id), '{}') into v_inbound
        from app.notify_outbox o
        where o.studio_id = v_studio and o.source = 'inbound' and o.data ->> 'from' = v_phone;
        if cardinality(v_inbound) > 0 then
            -- The forwarded text lives in the notices (body) and the composed sends.
            update app.notifications n
            set title = app.privacy_clip(app.privacy_scrub_text(n.title, v_rules, true), 500),
                body = v_removed
            where n.outbox_id = any(v_inbound) and n.body is distinct from v_removed;
            update app.notify_sends s
            set status = 'cancelled', cancel_reason = 'privacy', payload = null,
                updated_at = now(), final_at = coalesce(s.final_at, p_at)
            where s.outbox_id = any(v_inbound) and s.status in ('held', 'queued');
            update app.notify_sends s
            set payload = null
            where s.outbox_id = any(v_inbound) and s.payload is not null;
            delete from app.notify_outbox o where o.id = any(v_inbound);
        end if;
    end if;

    -- Their own notification rows go.
    delete from app.notify_sends s where s.user_id = p_user;
    delete from app.notifications n where n.user_id = p_user;
    delete from app.notify_prefs p where p.user_id = p_user;
    delete from app.notify_profiles f where f.user_id = p_user;
    -- whatsapp_consent is append-only (the consent record) and holds no contact value.

    -- Other people's rows that mention them.
    if v_rules.probe is null then
        return;
    end if;
    -- Questions about a plan that other people wrote.
    update app.plan_questions q
    set body = x.body
    from (select p.id, app.privacy_clip(
                     app.privacy_scrub_text(p.body, v_rules, p.project_id = any(v_projects)), 500) as body
          from app.plan_questions p
          where p.studio_id = v_studio and p.body ~* v_rules.probe) x
    where q.id = x.id and q.body is distinct from x.body;
    -- What other people asked a colleague to look at (0049).
    update app.qc_requests q
    set look_at = x.look_at
    from (select r.id, app.privacy_clip(
                     app.privacy_scrub_text(r.look_at, v_rules, r.project_id = any(v_projects)), 300) as look_at
          from app.qc_requests r
          where r.studio_id = v_studio and r.look_at ~* v_rules.probe) x
    where q.id = x.id and q.look_at is distinct from x.look_at;
    -- Outbox rows linked to the person: their projects, their own actions, about them, or
    -- linked to nothing at all.
    select coalesce(array_agg(o.id), '{}') into v_linked
    from app.notify_outbox o
    where o.studio_id = v_studio
      and (o.project_id = any(v_projects) or o.actor_id = p_user or o.subject_id = p_user
           or strpos(o.data::text, p_user::text) > 0
           or (o.project_id is null and o.actor_id is null and o.subject_id is null
               and not o.data ? 'person_id'));
    update app.notify_outbox o
    set data = x.data
    from (select q.id, app.privacy_scrub_text_json(q.data, v_rules, q.id = any(v_linked)) as data
          from app.notify_outbox q
          where q.studio_id = v_studio and q.data::text ~* v_rules.probe) x
    where o.id = x.id and o.data is distinct from x.data;
    -- Notices and sends: linked through their outbox row or project; one whose outbox row is
    -- already purged and that names no project may be about anybody.
    update app.notifications n
    set title = x.title, body = x.body
    from (select q.id,
                 app.privacy_clip(app.privacy_scrub_text(q.title, v_rules, l.linked), 500) as title,
                 app.privacy_clip(app.privacy_scrub_text(q.body, v_rules, l.linked), 4000) as body
          from app.notifications q
          cross join lateral (select
              coalesce(q.project_id = any(v_projects), false)
              or coalesce(q.outbox_id = any(v_linked), false)
              or (q.project_id is null and q.outbox_id is null) as linked) l
          where q.studio_id = v_studio
            and (q.title ~* v_rules.probe or q.body ~* v_rules.probe)) x
    where n.id = x.id and (n.title, n.body) is distinct from (x.title, x.body);
    update app.notify_sends s
    set payload = x.payload, batch_items = x.batch_items
    from (select q.id,
                 app.privacy_scrub_text_json(q.payload, v_rules, l.linked) as payload,
                 app.privacy_scrub_text_json(q.batch_items, v_rules, l.linked) as batch_items
          from app.notify_sends q
          cross join lateral (select
              coalesce(q.project_id = any(v_projects), false)
              or coalesce(q.outbox_id = any(v_linked), false)
              or (q.project_id is null and q.outbox_id is null) as linked) l
          where q.studio_id = v_studio
            and (q.payload::text ~* v_rules.probe or q.batch_items::text ~* v_rules.probe)) x
    where s.id = x.id
      and (s.payload, s.batch_items) is distinct from (x.payload, x.batch_items);
end
$$;
