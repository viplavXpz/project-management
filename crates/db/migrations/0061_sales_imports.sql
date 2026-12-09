-- Sales CRM, lane F: imports (design 10.2, 10.3). A file or an Apollo list is staged row by row
-- (nothing is written to people), then a background job writes it in small batches, each its
-- own transaction. Every row keeps its outcome, so a job that dies half-way carries on from the
-- last finished batch and writes no row twice.
--
-- Access: only holders of sales.import (and the sales system context, for the job) reach these
-- tables; a rep sees none of it. People an import made stay visible to reps through the
-- ordinary sales_people policy.

-- Who may read and write imports: sales.import, or the sales system context (the job).
create function app.sales_import_access() returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_has_cap('sales.import')
        or (app.current_user_id() is null and app.sales_system_studio() is not null)
$$;
revoke all on function app.sales_import_access() from public;
grant execute on function app.sales_import_access() to xp_app;

create table app.sales_import_jobs (
    id                uuid primary key default uuidv7(),
    studio_id         uuid not null references app.studios (id),
    source            text not null check (source in ('sheet', 'apollo')),
    list_id           uuid null,
    list_name         text null,
    file_name         text null,
    apollo_list_id    text null,
    -- The file's header row, so a mapping can be chosen (and changed) after the upload.
    headers           jsonb not null default '[]'::jsonb,
    mapping           jsonb null,
    options           jsonb not null default '{}'::jsonb,
    state             text not null default 'staged'
                      check (state in ('staged', 'running', 'done', 'failed', 'undone')),
    total             int not null default 0,
    done              int not null default 0,
    created           int not null default 0,
    merged            int not null default 0,
    skipped_no_number int not null default 0,
    skipped_other     int not null default 0,
    review            int not null default 0,
    started_by        uuid null,
    created_at        timestamptz not null,
    started_at        timestamptz null,
    finished_at       timestamptz null,
    error             text null check (error is null or length(error) <= 2000),
    unique (id, studio_id),
    foreign key (list_id, studio_id) references app.sales_lists (id, studio_id),
    foreign key (started_by, studio_id) references app.users (id, studio_id)
);
create index sales_import_jobs_recent_idx on app.sales_import_jobs (studio_id, created_at desc);

create table app.sales_import_rows (
    job_id     uuid not null,
    studio_id  uuid not null references app.studios (id),
    -- The row's number in the file (the header is row 1).
    n          int not null,
    -- Sheet rows: {"cells": [..]} read through the mapping at write time; Apollo rows:
    -- {"mapped": {..}} (already a person's fields).
    data       jsonb not null,
    outcome    text null check (outcome in ('created', 'merged', 'skipped', 'review')),
    person_id  uuid null,
    -- Why: a skip reason, or the review reason.
    reason     text null,
    -- The people a review row may be (one or two).
    matches    uuid[] not null default '{}',
    decision   text null check (decision in ('merge', 'create', 'skip', 'mark_repeat')),
    decided_by uuid null,
    decided_at timestamptz null,
    primary key (job_id, n),
    foreign key (job_id, studio_id) references app.sales_import_jobs (id, studio_id) on delete cascade
);
create index sales_import_rows_review_idx on app.sales_import_rows (job_id, n)
    where outcome = 'review';
create index sales_import_rows_todo_idx on app.sales_import_rows (job_id, n) where outcome is null;

-- Every person an import touched: created by it, or found again and stamped.
create table app.sales_people_imports (
    person_id uuid not null,
    job_id    uuid not null,
    studio_id uuid not null references app.studios (id),
    created   boolean not null,
    primary key (person_id, job_id),
    foreign key (person_id, studio_id) references app.sales_people (id, studio_id) on delete cascade,
    foreign key (job_id, studio_id) references app.sales_import_jobs (id, studio_id) on delete cascade
);
create index sales_people_imports_job_idx on app.sales_people_imports (job_id, created, person_id);

-- Companies an import made, so an undo can take away the ones left with nobody.
create table app.sales_import_companies (
    company_id uuid not null,
    job_id     uuid not null,
    studio_id  uuid not null references app.studios (id),
    primary key (company_id, job_id),
    foreign key (company_id, studio_id) references app.sales_companies (id, studio_id) on delete cascade,
    foreign key (job_id, studio_id) references app.sales_import_jobs (id, studio_id) on delete cascade
);

alter table app.sales_import_jobs enable row level security;
alter table app.sales_import_jobs force row level security;
alter table app.sales_import_rows enable row level security;
alter table app.sales_import_rows force row level security;
alter table app.sales_people_imports enable row level security;
alter table app.sales_people_imports force row level security;
alter table app.sales_import_companies enable row level security;
alter table app.sales_import_companies force row level security;

create policy owner_all on app.sales_import_jobs as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_import_rows as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_people_imports as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_import_companies as permissive for all to xp_migrator using (true) with check (true);

create policy app_all on app.sales_import_jobs as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()))
    with check (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()));
create policy app_all on app.sales_import_rows as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()))
    with check (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()));
create policy app_all on app.sales_people_imports as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()))
    with check (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()));
create policy app_all on app.sales_import_companies as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()))
    with check (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()));

grant select, insert, update, delete on app.sales_import_jobs to xp_app;
grant select, insert, update, delete on app.sales_import_rows to xp_app;
grant select, insert, update, delete on app.sales_people_imports to xp_app;
grant select, insert, update, delete on app.sales_import_companies to xp_app;
