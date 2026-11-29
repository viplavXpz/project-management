-- Indexes for lookups that ran as sequential scans (review B-6): a project's tasks and
-- milestone assignees, and a milestone's date-change requests and client delay flags (also
-- what a milestone delete's cascade / set-null has to find).
create index tasks_project_idx on app.tasks (project_id);
create index milestone_assignees_project_idx on app.milestone_assignees (project_id);
create index date_change_milestone_idx on app.date_change_requests (milestone_id);
create index client_delay_flags_milestone_idx on app.client_delay_flags (milestone_id);
