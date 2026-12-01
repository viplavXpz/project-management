-- Plan 5: the schedule and My work.
--
-- 1. (S1) GiST indexes on the planned date ranges of milestones and tasks. The schedule window
--    reads every bar overlapping [from, to] with
--      daterange(planned_start, planned_end, '[]') && daterange($from, $to, '[]')
--    which these expression indexes serve (D12).
-- 2. (S1 for S4, D16) The new capability `work.status_own` ("Update the status of my own work")
--    for the built-in Artist, Freelancer, Lead and Admin roles of existing studios. Re-seeding
--    never tops up Lead (Plan 3B D2 lesson), so Lead and Admin are granted here too. Custom roles
--    are not touched.
--
-- Nothing here references objects of 0022/0023 (Plan 4), so either plan can merge first.

------------------------------------------------------------------------------------------
-- 1. Date-range indexes
------------------------------------------------------------------------------------------

create index milestones_dates_gist on app.milestones
    using gist (daterange(planned_start, planned_end, '[]'));
create index tasks_dates_gist on app.tasks
    using gist (daterange(planned_start, planned_end, '[]'));

------------------------------------------------------------------------------------------
-- 2. work.status_own for the built-in studio roles
------------------------------------------------------------------------------------------

insert into app.role_capabilities (role_id, studio_id, cap_key)
select r.id, r.studio_id, 'work.status_own'
from app.roles r
where r.is_builtin and r.builtin_key in ('artist', 'freelancer', 'lead', 'admin')
on conflict (role_id, cap_key) do nothing;
