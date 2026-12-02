-- UX redesign S3: starting work.
--   1. Templates can store how long each milestone takes, and when a template was last used.
--   2. A project's client company can be corrected while nothing has reached a client.
--   3. The outbox finds the earlier rows of one subject (a change undone within 30 seconds).
--   4. A client's question about the plan they were sent.
-- Redefined: app.notify_forget_core, from 0038 (the latest definition), with the plan questions
-- added. Everything else is new.

------------------------------------------------------------------------------------------
-- 1. Templates
------------------------------------------------------------------------------------------

-- Working days; null when nobody has said (the plan then gives every milestone equal time).
alter table app.template_milestones
    add column length_days int null check (length_days between 1 and 250);
alter table app.milestone_templates add column last_used_at timestamptz null;
-- The row policy (studio only, same studio) already covers updates.
grant update (last_used_at) on app.milestone_templates to xp_app;

------------------------------------------------------------------------------------------
-- 2. The client company of a project
------------------------------------------------------------------------------------------

-- Whether the company is settled: something was sent to or shared with a client, or a client
-- person was ever invited. Definer: the answer must not depend on which rows the caller may read.
-- Internal ("_raw"): called by the two functions below only.
create function app.project_company_fixed_raw(p_project uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (select 1 from app.plan_snapshots where project_id = p_project)
        or exists (select 1 from app.versions where project_id = p_project
                     and (visibility = 'shared' or client_number is not null))
        or exists (select 1 from app.date_change_requests where project_id = p_project)
        or exists (select 1 from app.project_history where project_id = p_project)
        or exists (select 1 from app.studio_notes where project_id = p_project and body <> '')
        or exists (select 1 from app.invitations where project_id = p_project)
        or exists (select 1 from app.project_members where project_id = p_project and role_id is not null)
$$;
revoke all on function app.project_company_fixed_raw(uuid) from public;

-- For the request: a studio person, about a project they can see. Anyone else is told "fixed".
create function app.project_company_fixed(p_project uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case
        when app.current_side() = 'studio' and p_project in (select app.visible_project_ids())
        then app.project_company_fixed_raw(p_project)
        else true end
$$;
revoke all on function app.project_company_fixed(uuid) from public;
grant execute on function app.project_company_fixed(uuid) to xp_app;

-- The company of a visible project, held against a change until the transaction ends (an
-- invitation made meanwhile can never end up in another company than its project).
create function app.hold_project_company(p_project uuid) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_company uuid;
begin
    if p_project not in (select app.visible_project_ids()) then
        return null;
    end if;
    select client_company_id into v_company from app.projects where id = p_project for key share;
    return v_company;
end
$$;
revoke all on function app.hold_project_company(uuid) from public;
grant execute on function app.hold_project_company(uuid) to xp_app;

-- The backstop under the API's check.
create function app.projects_company_guard() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if new.client_company_id is distinct from old.client_company_id
       and app.current_user_id() is not null
       and (app.current_side() is distinct from 'studio' or app.project_company_fixed_raw(old.id)) then
        raise exception 'company_fixed' using errcode = 'P0001';
    end if;
    return new;
end
$$;
revoke all on function app.projects_company_guard() from public;
grant execute on function app.projects_company_guard() to xp_app;
create trigger projects_company_guard before update of client_company_id on app.projects
    for each row execute function app.projects_company_guard();
grant update (client_company_id) on app.projects to xp_app;

------------------------------------------------------------------------------------------
-- 3. Undone within 30 seconds
------------------------------------------------------------------------------------------

create index notify_outbox_subject_idx on app.notify_outbox (subject_id, at) where subject_id is not null;

------------------------------------------------------------------------------------------
-- 4. "Something doesn't work": a question about the sent plan
------------------------------------------------------------------------------------------

-- It never changes the plan. Open until it is marked answered, the plan it is about is confirmed,
-- or a newer plan is sent (derived, see app.plan_question_open).
create table app.plan_questions (
    id          uuid primary key default uuidv7(),
    studio_id   uuid not null references app.studios (id),
    project_id  uuid not null,
    snapshot_id uuid not null references app.plan_snapshots (id) on delete cascade,
    body        text not null check (btrim(body) <> '' and char_length(body) <= 500),
    asked_by    uuid not null,
    asked_at    timestamptz not null,
    answered_by uuid null,
    answered_at timestamptz null,
    check ((answered_by is null) = (answered_at is null)),
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade,
    foreign key (asked_by, studio_id) references app.users (id, studio_id),
    foreign key (answered_by, studio_id) references app.users (id, studio_id)
);
create index plan_questions_project_idx on app.plan_questions (project_id, asked_at);
create index plan_questions_snapshot_idx on app.plan_questions (snapshot_id, asked_by);
create index plan_questions_asked_by_idx on app.plan_questions (asked_by);

alter table app.plan_questions enable row level security;
alter table app.plan_questions force row level security;
create policy owner_all on app.plan_questions as permissive for all to xp_migrator using (true) with check (true);
create policy notifier_select on app.plan_questions as permissive for select to xp_notifier using (true);
-- Both sides of the project read it. Writing: only through app.ask_plan_question, and "answered"
-- by a studio person who may send the plan.
create policy app_select on app.plan_questions as permissive for select to xp_app
    using (studio_id = (select app.current_studio_id())
           and project_id in (select app.visible_project_ids()));
create policy app_answer on app.plan_questions as permissive for update to xp_app
    using (studio_id = (select app.current_studio_id())
           and (select app.current_side()) = 'studio'
           and project_id in (select app.visible_project_ids())
           and (select app.current_user_has_project_cap(project_id, 'plan.send')))
    with check (answered_by = (select app.current_user_id()));
grant select on app.plan_questions to xp_app, xp_notifier;
grant update (answered_by, answered_at) on app.plan_questions to xp_app;
create trigger plan_questions_archived_guard before insert or update or delete on app.plan_questions
    for each row execute function app.refuse_when_archived('project_id');

-- Whether a question still waits: not answered, and the plan it is about is the newest one and
-- not confirmed (a plan taken back to change it is being answered, not answered yet).
-- Runs with the caller's rights.
create function app.plan_question_open(q app.plan_questions) returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select q.answered_at is null and exists (
        select 1 from app.plan_snapshots s join app.projects p on p.id = s.project_id
        where s.id = q.snapshot_id and s.status in ('sent', 'withdrawn')
          and p.plan_status <> 'confirmed' and p.archived_at is null
          and not exists (select 1 from app.plan_snapshots n
                          where n.project_id = s.project_id and n.version > s.version))
$$;
revoke all on function app.plan_question_open(app.plan_questions) from public;
grant execute on function app.plan_question_open(app.plan_questions) to xp_app, xp_notifier;

-- A client member asks about the plan that is waiting for them. Under the project's row lock, so
-- the limit holds for two requests at once and the plan cannot change in between. Writes the row
-- and its outbox entry (ids only: the fan-out reads the text). Answers 'ok' with the id, the
-- plan version and the time used, or the refusal.
create function app.ask_plan_question(p_project uuid, p_body text, p_at timestamptz, p_max integer)
returns table (outcome text, question uuid, plan_version integer, asked timestamptz)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
    v_studio uuid := app.current_studio_id();
    v_plan text;
    v_archived boolean;
    v_snapshot uuid;
    v_version integer;
    v_id uuid := uuidv7();
    v_at timestamptz;
begin
    if app.current_side() is distinct from 'client'
       or p_project not in (select app.visible_project_ids())
       or not app.current_user_has_project_cap(p_project, 'project.view') then
        return query select 'not_found'::text, null::uuid, null::integer, null::timestamptz;
        return;
    end if;
    select p.plan_status, p.archived_at is not null into v_plan, v_archived
    from app.projects p where p.id = p_project and p.studio_id = v_studio for no key update;
    if v_archived then
        return query select 'project_archived'::text, null::uuid, null::integer, null::timestamptz;
        return;
    end if;
    select s.id, s.version into v_snapshot, v_version
    from app.plan_snapshots s where s.project_id = p_project and s.status = 'sent';
    if v_plan is distinct from 'sent' or v_snapshot is null then
        return query select 'not_sent'::text, null::uuid, null::integer, null::timestamptz;
        return;
    end if;
    if (select count(*) from app.plan_questions q
        where q.snapshot_id = v_snapshot and q.asked_by = v_user) >= p_max then
        return query select 'too_many_questions'::text, null::uuid, null::integer, null::timestamptz;
        return;
    end if;
    v_at := app.project_clock(p_project, p_at);
    insert into app.plan_questions (id, studio_id, project_id, snapshot_id, body, asked_by, asked_at)
    values (v_id, v_studio, p_project, v_snapshot, p_body, v_user, v_at);
    insert into app.notify_outbox
        (studio_id, source, action, project_id, actor_id, subject_type, subject_id, data, at, dedupe_key)
    values (v_studio, 'scan', 'plan_question', p_project, v_user, 'plan_question', v_id,
            jsonb_build_object('event', 'plan_question'), v_at, 'plan_question:' || v_id);
    perform pg_notify('xp_notify', '');
    return query select 'ok'::text, v_id, v_version, v_at;
end
$$;
revoke all on function app.ask_plan_question(uuid, text, timestamptz, integer) from public;
grant execute on function app.ask_plan_question(uuid, text, timestamptz, integer) to xp_app;

-- Forgetting a person (from 0038): their questions lose their text, other people's lose their
-- name and contact values. Run by the erasure and by app.privacy_reapply.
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
    if cardinality(v_asked) > 0 then
        update app.notifications n set body = v_removed
        where n.outbox_id = any(v_asked) and n.body is distinct from v_removed;
        update app.notify_sends s
        set status = 'cancelled', cancel_reason = 'privacy', payload = null,
            updated_at = now(), final_at = coalesce(s.final_at, p_at)
        where s.outbox_id = any(v_asked) and s.status in ('held', 'queued');
        update app.notify_sends s set payload = null
        where s.outbox_id = any(v_asked) and s.status <> 'sending' and s.payload is not null;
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
            where s.outbox_id = any(v_inbound) and s.status <> 'sending' and s.payload is not null;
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
