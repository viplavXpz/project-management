-- Date order re-sorts a draft plan only (review of the lead page, minor 7, 17 Dec 2026).
--
-- On a project in date order (every new project, UX D4) any change of a milestone's dates
-- re-sorted the positions at commit, even on a plan the client has (sent or confirmed). That
-- passed by `db::milestones::reorder`'s rule: on such a plan client milestones may not change
-- places out of their due-date order, and a reorder that moves them takes the plan back. A plan
-- the client has keeps its order now; it is sorted again once it is a draft (an edit that takes
-- it back makes it one in the same transaction, before this deferred trigger runs).
--
-- The function is 0100's but for the plan's status. Nothing else changes.

create or replace function app.keep_date_order() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if exists (select 1 from app.projects p
               where p.id = new.project_id and p.milestone_order = 'date' and p.archived_at is null
                 and p.plan_status = 'draft') then
        perform app.milestones_in_date_order(new.project_id);
    end if;
    return null;
end
$$;
