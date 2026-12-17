-- Apollo: find numbers and emails (15 Dec 2026). Expand-only: the previous version never reads
-- or writes these tables.
--
-- 1. app.sales_apollo_fetches: one row per press of "Find numbers and emails" (an Apollo
--    import's leads, or leads ticked in the People table), with its progress. Written by the
--    sales lead (sales.import) and the background job (the sales system context).
-- 2. app.sales_apollo_fetch_people: the leads of a press, in order, each with what it wanted
--    (an email, a number), whether its batch went to Apollo, and where its number stands
--    (waiting, found, none). A rep reads the rows of leads they can see: the Details tab says
--    "Number on its way from Apollo" or "Apollo found no number".
-- 3. app.sales_apollo_requests: one row per Apollo call that asked for numbers. Apollo sends
--    them to /api/sales/apollo/numbers/{token}; only the token's SHA-256 is kept. A token is
--    single-use and expires after 24 hours.

create table app.sales_apollo_fetches (
    id             uuid primary key default uuidv7(),
    studio_id      uuid not null references app.studios (id),
    -- The Apollo import whose leads these are; null for leads ticked in the People table.
    import_job_id  uuid null,
    started_by     uuid not null,
    want_phone     boolean not null,
    state          text not null default 'running' check (state in ('running', 'done', 'stopped')),
    stop_reason    text null check (stop_reason in ('out_of_credits', 'key_refused', 'not_set_up', 'failed')),
    total          int not null default 0 check (total >= 0),
    done           int not null default 0 check (done >= 0),
    emails_found   int not null default 0 check (emails_found >= 0),
    numbers_asked  int not null default 0 check (numbers_asked >= 0),
    created_at     timestamptz not null,
    -- The job's last sign of life: a press still "running" an hour after it reads as stopped
    -- (its job died), and its leads are free again.
    heartbeat_at   timestamptz not null,
    finished_at    timestamptz null,
    unique (id, studio_id),
    foreign key (import_job_id, studio_id) references app.sales_import_jobs (id, studio_id)
        on delete set null (import_job_id),
    foreign key (started_by, studio_id) references app.users (id, studio_id)
);
create index sales_apollo_fetches_import_idx on app.sales_apollo_fetches (import_job_id, created_at desc)
    where import_job_id is not null;
create index sales_apollo_fetches_running_idx on app.sales_apollo_fetches (studio_id)
    where state = 'running';

create table app.sales_apollo_requests (
    id          uuid primary key default uuidv7(),
    studio_id   uuid not null references app.studios (id),
    fetch_id    uuid not null,
    token_hash  bytea not null unique check (length(token_hash) = 32),
    created_at  timestamptz not null,
    expires_at  timestamptz not null,
    used_at     timestamptz null,
    unique (id, studio_id),
    foreign key (fetch_id, studio_id) references app.sales_apollo_fetches (id, studio_id) on delete cascade
);
create index sales_apollo_requests_fetch_idx on app.sales_apollo_requests (fetch_id);

create table app.sales_apollo_fetch_people (
    fetch_id          uuid not null,
    person_id         uuid not null,
    studio_id         uuid not null references app.studios (id),
    -- The lead's place in the press (batches go in this order).
    n                 int not null,
    want_email        boolean not null,
    want_phone        boolean not null,
    -- When its batch was taken for Apollo, just before the call (null: not yet). Never sent
    -- again once set: a call that got no answer is not paid twice.
    sent_at           timestamptz null,
    request_id        uuid null,
    -- Apollo's id of the person it matched (the webhook names people by it).
    apollo_person_id  text null,
    email_found       boolean not null default false,
    phone_state       text null check (phone_state in ('waiting', 'found', 'none')),
    -- A wait ends here: past it, the lead reads "Apollo found no number".
    phone_until       timestamptz null,
    primary key (fetch_id, person_id),
    foreign key (fetch_id, studio_id) references app.sales_apollo_fetches (id, studio_id) on delete cascade,
    foreign key (person_id, studio_id) references app.sales_people (id, studio_id) on delete cascade,
    foreign key (request_id, studio_id) references app.sales_apollo_requests (id, studio_id)
        on delete set null (request_id)
);
create index sales_apollo_fetch_people_todo_idx on app.sales_apollo_fetch_people (fetch_id, n)
    where sent_at is null;
create index sales_apollo_fetch_people_person_idx on app.sales_apollo_fetch_people (person_id);
create index sales_apollo_fetch_people_request_idx on app.sales_apollo_fetch_people (request_id)
    where request_id is not null;

alter table app.sales_apollo_fetches enable row level security;
alter table app.sales_apollo_fetches force row level security;
alter table app.sales_apollo_requests enable row level security;
alter table app.sales_apollo_requests force row level security;
alter table app.sales_apollo_fetch_people enable row level security;
alter table app.sales_apollo_fetch_people force row level security;

create policy owner_all on app.sales_apollo_fetches as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_apollo_requests as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_apollo_fetch_people as permissive for all to xp_migrator using (true) with check (true);

-- The press and its requests: sales.import, or the sales system context (the job, the webhook).
create policy app_all on app.sales_apollo_fetches as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()))
    with check (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()));
create policy app_all on app.sales_apollo_requests as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()))
    with check (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()));

-- The leads of a press: written like the press; read also by whoever sees the lead.
create policy app_write on app.sales_apollo_fetch_people as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()))
    with check (studio_id = (select app.sales_studio_id()) and (select app.sales_import_access()));
create policy app_select on app.sales_apollo_fetch_people as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and exists (select 1 from app.sales_people p where p.id = person_id));

grant select, insert, update, delete on app.sales_apollo_fetches to xp_app;
grant select, insert, update, delete on app.sales_apollo_requests to xp_app;
grant select, insert, update, delete on app.sales_apollo_fetch_people to xp_app;
