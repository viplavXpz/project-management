-- Review fixes (C-2, P-1, B2-3, P-11): date-change requests become change requests.
--
-- * `kind`: `move` (a new agreed date, as before), `remove` (delete a milestone whose date is
--   agreed) or `make_internal` (turn it into an internal milestone, which drops the agreed date).
--   Both of the latter need the client's approval exactly like a date move; `to_date` is set for
--   moves only. One pending request per milestone, whatever its kind (index from 0006).
-- * History survives the milestone: the request keeps the milestone's name, and deleting the
--   milestone sets `milestone_id` to null instead of deleting the client's decisions. Requests
--   now belong to their project directly (deleting a project still removes them).
-- * Approving a removal deletes the milestone from a client context, so the milestone delete
--   policy accepts a client while the change window is open (as the update policy already does).

alter table app.date_change_requests
    add column kind text not null default 'move'
        check (kind in ('move', 'remove', 'make_internal')),
    add column milestone_name text;

update app.date_change_requests r
set milestone_name = m.name
from app.milestones m
where m.id = r.milestone_id;

alter table app.date_change_requests
    alter column milestone_name set not null,
    alter column to_date drop not null,
    alter column milestone_id drop not null,
    add constraint date_change_requests_milestone_name_check check (btrim(milestone_name) <> ''),
    add constraint date_change_requests_to_date_check check ((kind = 'move') = (to_date is not null));

-- Requests inserted without a name take the milestone's current name.
create function app.fill_change_request_name() returns trigger
language plpgsql
as $$
begin
    if new.milestone_name is null then
        select m.name into new.milestone_name from app.milestones m where m.id = new.milestone_id;
    end if;
    return new;
end
$$;
create trigger date_change_requests_fill_name before insert on app.date_change_requests
    for each row execute function app.fill_change_request_name();
revoke all on function app.fill_change_request_name() from public;
grant execute on function app.fill_change_request_name() to xp_app;

do $$
declare
    fk text;
begin
    select conname into fk
    from pg_constraint
    where conrelid = 'app.date_change_requests'::regclass
      and contype = 'f'
      and confrelid = 'app.milestones'::regclass;
    execute format('alter table app.date_change_requests drop constraint %I', fk);
end
$$;

alter table app.date_change_requests
    add constraint date_change_requests_milestone_fkey
        foreign key (milestone_id, project_id, studio_id)
        references app.milestones (id, project_id, studio_id) on delete set null (milestone_id),
    add constraint date_change_requests_project_fkey
        foreign key (project_id, studio_id)
        references app.projects (id, studio_id) on delete cascade;

drop policy app_delete on app.milestones;
create policy app_delete on app.milestones as permissive for delete to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.change_window_open()))
    );
