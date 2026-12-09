-- Sales CRM, Wave 0 Task 2 (contract C2): the timeline, calls and sales attachments.
-- Visible through the person (contract C1). A call or attachment with no person (an unknown
-- caller, a brochure) is visible to its rep or creator and to the sales lead.

create table app.sales_timeline (
    id        uuid primary key default uuidv7(),
    studio_id uuid not null references app.studios (id),
    person_id uuid not null,
    at        timestamptz not null,
    actor_id  uuid null,
    kind      text not null check (kind in
              ('note', 'status', 'owner', 'import', 'meeting', 'whatsapp', 'email', 'call', 'onboarded')),
    summary   text not null default '',
    data      jsonb not null default '{}'::jsonb,
    ref_id    uuid null,
    twenty_id text null,
    created_at timestamptz not null default now(),
    unique (id, studio_id),
    foreign key (person_id, studio_id) references app.sales_people (id, studio_id) on delete cascade,
    foreign key (actor_id, studio_id) references app.users (id, studio_id)
);
create index sales_timeline_person_idx on app.sales_timeline (person_id, at desc, id desc);
create unique index sales_timeline_twenty_idx on app.sales_timeline (studio_id, twenty_id)
    where twenty_id is not null;

create table app.sales_calls (
    id               uuid primary key default uuidv7(),
    studio_id        uuid not null references app.studios (id),
    person_id        uuid null,
    -- Null only for an incoming call that reached no rep (an unknown caller nobody answered).
    rep_id           uuid null,
    direction        text not null check (direction in ('out', 'in')),
    source           text not null check (source in ('browser', 'phone')),
    number_e164      text not null,
    result           text null check (result in ('answered', 'no_answer', 'busy', 'declined', 'failed', 'missed')),
    started_at       timestamptz not null,
    answered_at      timestamptz null,
    ended_at         timestamptz null,
    duration_s       int null check (duration_s >= 0),
    talk_s           int null check (talk_s >= 0),
    provider         text null,
    provider_call_id text null,
    provider_raw     jsonb null,
    wrapped_up_at    timestamptz null,
    timeline_id      uuid null,
    transcript       text null,
    ai_suggestion    jsonb null,
    twenty_id        text null,
    created_at       timestamptz not null default now(),
    unique (id, studio_id),
    unique (studio_id, provider, provider_call_id),
    check (rep_id is not null or direction = 'in'),
    foreign key (person_id, studio_id) references app.sales_people (id, studio_id) on delete set null (person_id),
    foreign key (rep_id, studio_id) references app.users (id, studio_id)
);
create index sales_calls_rep_idx on app.sales_calls (studio_id, rep_id, started_at);
create index sales_calls_person_idx on app.sales_calls (person_id, started_at desc);
create unique index sales_calls_twenty_idx on app.sales_calls (studio_id, twenty_id)
    where twenty_id is not null;

create table app.sales_attachments (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    kind         text not null check (kind in ('recording', 'brochure', 'whatsapp_media', 'email_attachment')),
    object_key   text not null unique,
    file_name    text not null,
    content_type text not null,
    bytes        bigint not null check (bytes >= 0),
    person_id    uuid null,
    ref_id       uuid null,
    created_by   uuid null,
    twenty_id    text null,
    created_at   timestamptz not null default now(),
    unique (id, studio_id),
    check (object_key = 'sales/' || studio_id || '/' || kind || '/' || id),
    foreign key (person_id, studio_id) references app.sales_people (id, studio_id) on delete set null (person_id),
    foreign key (created_by, studio_id) references app.users (id, studio_id)
);
create index sales_attachments_person_idx on app.sales_attachments (person_id);
create index sales_attachments_ref_idx on app.sales_attachments (ref_id) where ref_id is not null;
create unique index sales_attachments_twenty_idx on app.sales_attachments (studio_id, twenty_id)
    where twenty_id is not null;

alter table app.sales_timeline enable row level security;
alter table app.sales_timeline force row level security;
alter table app.sales_calls enable row level security;
alter table app.sales_calls force row level security;
alter table app.sales_attachments enable row level security;
alter table app.sales_attachments force row level security;

create policy owner_all on app.sales_timeline    as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_calls       as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_attachments as permissive for all to xp_migrator using (true) with check (true);

create policy app_all on app.sales_timeline as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and exists (select 1 from app.sales_people p where p.id = person_id))
    with check (studio_id = (select app.sales_studio_id())
                and exists (select 1 from app.sales_people p where p.id = person_id));

create policy app_all on app.sales_calls as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all())
                or (person_id is null and rep_id in (select app.sales_visible_owner_ids()))
                or exists (select 1 from app.sales_people p where p.id = person_id)))
    with check (studio_id = (select app.sales_studio_id())
                and ((select app.sales_sees_all())
                     or (person_id is null and rep_id in (select app.sales_visible_owner_ids()))
                     or exists (select 1 from app.sales_people p where p.id = person_id)));

-- Brochures (no person) are read by every sales user; written by their creator or the lead.
create policy app_brochures on app.sales_attachments as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and kind = 'brochure'
           and (select app.sales_has_cap('sales.use')));
create policy app_all on app.sales_attachments as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all())
                or (person_id is null and created_by in (select app.sales_visible_owner_ids()))
                or exists (select 1 from app.sales_people p where p.id = person_id)))
    with check (studio_id = (select app.sales_studio_id())
                and ((select app.sales_sees_all())
                     or (person_id is null and created_by in (select app.sales_visible_owner_ids()))
                     or exists (select 1 from app.sales_people p where p.id = person_id)));

grant select, insert, update, delete on app.sales_timeline to xp_app;
grant select, insert, update, delete on app.sales_calls to xp_app;
grant select, insert, update, delete on app.sales_attachments to xp_app;
