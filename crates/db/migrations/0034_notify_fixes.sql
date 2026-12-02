-- FX4: fixes from the E2E verification of notifications.
--
--  1. DATA-7: `app.notify_from_audit` ignored `audit_events.project_id` (set by 0030's trigger
--     for every audit row), so an audit row whose data names no project and whose target is not
--     the project itself reached the outbox with no project; the fan-out then had to resolve it
--     from the subject. The outbox row now carries the audit row's project.
--  2. Rows of the outbox still waiting get the project their audit row has.

create or replace function app.notify_from_audit() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.notify_outbox
        (studio_id, source, source_id, action, project_id, actor_id, on_behalf_id,
         subject_type, subject_id, data, at)
    values (
        new.studio_id, 'audit', new.id::text, new.action,
        coalesce(app.notify_try_uuid(new.data ->> 'project'),
                 new.project_id,
                 case when new.target_type = 'project' then new.target_id end),
        new.actor_user_id,
        app.notify_try_uuid(new.data -> 'on_behalf' ->> 'id'),
        new.target_type, new.target_id, new.data, new.at);
    perform pg_notify('xp_notify', '');
    return null;
end
$$;

update app.notify_outbox o
   set project_id = a.project_id
  from app.audit_events a
 where o.source = 'audit' and o.status <> 'done' and o.project_id is null
   and a.id::text = o.source_id and a.project_id is not null;
