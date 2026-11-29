-- QA finding A-3: project codes are identifiers people type; "QA-A1" and "qa-a1" must be the same
-- code. Uniqueness now ignores letter case (the code keeps the spelling it was created with).

alter table app.projects drop constraint projects_studio_id_code_key;
create unique index projects_code_key on app.projects (studio_id, lower(code));
