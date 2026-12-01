-- Plan 5 fix round (gate C-1 / P-1 / S-3): a move asked from the schedule lands exactly where it
-- was dropped once the client agrees.
--
-- 1. `app.date_change_requests` keeps, for a request raised from the schedule, the span the
--    dragged item wanted (`wanted_start`, `wanted_end`) and, when it was a task, the task
--    (`task_id`). All null for requests from the project page, which keep extending the
--    milestone's end only. Set on insert only (no update grant). `task_id` has no foreign key on
--    purpose: a task deleted meanwhile must not turn the request into a milestone one; on
--    approval a task that is gone (or moved to another milestone) falls back to extending the
--    milestone's end.
-- 2. Applying that span when a client approves in the portal moves the milestone's tasks with
--    it (a shift) or the dragged task, so the client's context may read and update the tasks
--    of its visible projects **while the change window is open** (the same rule the milestone
--    update policy has since 0009). Outside the window nothing changes for clients: tasks stay
--    studio-only.

------------------------------------------------------------------------------------------
-- 1. The wanted span of a schedule request
------------------------------------------------------------------------------------------

alter table app.date_change_requests
    add column wanted_start date null,
    add column wanted_end   date null,
    add column task_id      uuid null,
    add constraint date_change_requests_wanted_check check (
        (wanted_start is null) = (wanted_end is null)
        and (wanted_start is null or (kind = 'move' and wanted_start <= wanted_end))
        and (task_id is null or wanted_start is not null)
    );

------------------------------------------------------------------------------------------
-- 2. Tasks in the client's change window
------------------------------------------------------------------------------------------

create policy app_client_window_select on app.tasks as permissive for select to xp_app
    using ((select app.change_window_open()) and project_id in (select app.visible_project_ids()));
create policy app_client_window_update on app.tasks as permissive for update to xp_app
    using ((select app.change_window_open()) and project_id in (select app.visible_project_ids()))
    with check ((select app.change_window_open()) and project_id in (select app.visible_project_ids()));
