-- Sales CRM lane E: Google (Connect Google, email threads and templates, brochure, meetings).
--
-- Row-level security:
-- * sales_google_connections: a rep's own row only (never the sales lead's to read: it holds
--   that rep's encrypted tokens), and the sales system context (the mailbox check).
-- * sales_email_sends: the rep's own send reservations (Idempotency-Key), and the system context.
-- * sales_email_threads, sales_meetings: visible when the person is (contract C1 child tables).
-- * sales_email_messages: visible when its thread is.
-- * sales_email_templates: read by every sales user; written by sales.settings or the system
--   context.
-- Tokens are stored only sealed (AES-256-GCM, key outside the database).

------------------------------------------------------------------------------------------
-- Google connections (one per rep)
------------------------------------------------------------------------------------------
create table app.sales_google_connections (
    user_id           uuid primary key,
    studio_id         uuid not null references app.studios (id),
    email             text not null,
    scopes            text[] not null,
    refresh_token_enc bytea not null,
    access_token_enc  bytea null,
    access_expires_at timestamptz null,
    history_id        text null,
    state             text not null default 'connected' check (state in ('connected', 'needs_reconnect')),
    last_error        text null,
    connected_at      timestamptz not null,
    checked_at        timestamptz null,
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);
create index sales_google_connections_state_idx on app.sales_google_connections (studio_id, state);

alter table app.sales_google_connections enable row level security;
alter table app.sales_google_connections force row level security;
create policy owner_all on app.sales_google_connections as permissive for all to xp_migrator using (true) with check (true);
create policy app_all on app.sales_google_connections as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and (user_id = (select app.current_user_id())
                or ((select app.current_user_id()) is null and (select app.sales_system_studio()) is not null)))
    with check (studio_id = (select app.sales_studio_id())
                and (user_id = (select app.current_user_id())
                     or ((select app.current_user_id()) is null and (select app.sales_system_studio()) is not null)));
grant select, insert, update, delete on app.sales_google_connections to xp_app;

------------------------------------------------------------------------------------------
-- Email threads and messages (known people only)
------------------------------------------------------------------------------------------
create table app.sales_email_threads (
    id              uuid primary key default uuidv7(),
    studio_id       uuid not null references app.studios (id),
    person_id       uuid not null,
    rep_id          uuid not null,
    gmail_thread_id text not null,
    subject         text not null default '',
    last_at         timestamptz not null,
    unique (id, studio_id),
    unique (rep_id, gmail_thread_id, person_id),
    foreign key (person_id, studio_id) references app.sales_people (id, studio_id) on delete cascade,
    foreign key (rep_id, studio_id) references app.users (id, studio_id)
);
create index sales_email_threads_person_idx on app.sales_email_threads (person_id, last_at desc);

create table app.sales_email_messages (
    id               uuid primary key default uuidv7(),
    studio_id        uuid not null references app.studios (id),
    thread_id        uuid not null,
    direction        text not null check (direction in ('in', 'out')),
    gmail_message_id text not null,
    rfc_message_id   text null,
    from_addr        text not null,
    to_addrs         text[] not null default '{}',
    at               timestamptz not null,
    snippet          text not null default '',
    body_text        text not null default '',
    has_attachments  boolean not null default false,
    unique (thread_id, gmail_message_id),
    foreign key (thread_id, studio_id) references app.sales_email_threads (id, studio_id) on delete cascade
);
create index sales_email_messages_thread_idx on app.sales_email_messages (thread_id, at);

alter table app.sales_email_threads enable row level security;
alter table app.sales_email_threads force row level security;
alter table app.sales_email_messages enable row level security;
alter table app.sales_email_messages force row level security;
create policy owner_all on app.sales_email_threads  as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_email_messages as permissive for all to xp_migrator using (true) with check (true);
create policy app_all on app.sales_email_threads as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and exists (select 1 from app.sales_people p where p.id = person_id))
    with check (studio_id = (select app.sales_studio_id())
                and exists (select 1 from app.sales_people p where p.id = person_id));
create policy app_all on app.sales_email_messages as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and exists (select 1 from app.sales_email_threads t where t.id = thread_id))
    with check (studio_id = (select app.sales_studio_id())
                and exists (select 1 from app.sales_email_threads t where t.id = thread_id));
grant select, insert, update, delete on app.sales_email_threads to xp_app;
grant select, insert, update, delete on app.sales_email_messages to xp_app;

------------------------------------------------------------------------------------------
-- Sends under an Idempotency-Key (a double click sends once)
------------------------------------------------------------------------------------------
create table app.sales_email_sends (
    rep_id          uuid not null,
    idempotency_key text not null check (length(idempotency_key) between 1 and 200),
    studio_id       uuid not null references app.studios (id),
    person_id       uuid not null,
    state           text not null check (state in ('sending', 'sent')),
    answer          jsonb null,
    created_at      timestamptz not null,
    primary key (rep_id, idempotency_key),
    foreign key (rep_id, studio_id) references app.users (id, studio_id) on delete cascade,
    foreign key (person_id, studio_id) references app.sales_people (id, studio_id) on delete cascade
);
create index sales_email_sends_created_idx on app.sales_email_sends (studio_id, created_at);

alter table app.sales_email_sends enable row level security;
alter table app.sales_email_sends force row level security;
create policy owner_all on app.sales_email_sends as permissive for all to xp_migrator using (true) with check (true);
create policy app_all on app.sales_email_sends as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and (rep_id = (select app.current_user_id())
                or ((select app.current_user_id()) is null and (select app.sales_system_studio()) is not null)))
    with check (studio_id = (select app.sales_studio_id())
                and (rep_id = (select app.current_user_id())
                     or ((select app.current_user_id()) is null and (select app.sales_system_studio()) is not null)));
grant select, insert, update, delete on app.sales_email_sends to xp_app;

------------------------------------------------------------------------------------------
-- Templates (email and brochure)
------------------------------------------------------------------------------------------
create table app.sales_email_templates (
    id            uuid primary key default uuidv7(),
    studio_id     uuid not null references app.studios (id),
    kind          text not null check (kind in ('email', 'brochure')),
    name          text not null check (length(name) between 1 and 120),
    subject       text not null default '' check (length(subject) <= 300),
    body          text not null default '' check (length(body) <= 20000),
    attachment_id uuid null,
    link          text null check (link is null or length(link) <= 2000),
    active        boolean not null default true,
    created_at    timestamptz not null default now(),
    updated_at    timestamptz not null default now(),
    unique (studio_id, name),
    foreign key (attachment_id, studio_id) references app.sales_attachments (id, studio_id) on delete set null (attachment_id)
);

alter table app.sales_email_templates enable row level security;
alter table app.sales_email_templates force row level security;
create policy owner_all on app.sales_email_templates as permissive for all to xp_migrator using (true) with check (true);
create policy app_select on app.sales_email_templates as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.use'))));
create policy app_write on app.sales_email_templates as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_has_cap('sales.settings'))
                or ((select app.current_user_id()) is null and (select app.sales_system_studio()) is not null)))
    with check (studio_id = (select app.sales_studio_id())
                and ((select app.sales_has_cap('sales.settings'))
                     or ((select app.current_user_id()) is null and (select app.sales_system_studio()) is not null)));
grant select, insert, update, delete on app.sales_email_templates to xp_app;

-- The launch brochure template: placeholders the sales lead edits; no attachment until one is
-- uploaded.
insert into app.sales_email_templates (studio_id, kind, name, subject, body)
select s.id, 'brochure', 'Xperienz brochure',
       'Xperienz brochure for {{company}}',
       E'Hi {{first_name|there}},\n\nAs promised, here is our brochure.\n\nBest regards,\n{{rep_name}}'
from app.studios s
on conflict (studio_id, name) do nothing;

-- New studios get it too (studio creation calls app.sales_seed_studio).
create function app.sales_google_seed_studio() returns trigger
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.sales_email_templates (studio_id, kind, name, subject, body)
    values (new.id, 'brochure', 'Xperienz brochure',
            'Xperienz brochure for {{company}}',
            E'Hi {{first_name|there}},\n\nAs promised, here is our brochure.\n\nBest regards,\n{{rep_name}}')
    on conflict (studio_id, name) do nothing;
    return new;
end
$$;
revoke all on function app.sales_google_seed_studio() from public;
-- A trigger; as with the other sales triggers, xp_app may execute it (it cannot be called directly).
grant execute on function app.sales_google_seed_studio() to xp_app;
create trigger sales_google_seed_studio after insert on app.studios
    for each row execute function app.sales_google_seed_studio();

------------------------------------------------------------------------------------------
-- Meetings
------------------------------------------------------------------------------------------
create table app.sales_meetings (
    id                uuid primary key default uuidv7(),
    studio_id         uuid not null references app.studios (id),
    person_id         uuid not null,
    rep_id            uuid not null,
    at                timestamptz not null,
    minutes           int not null check (minutes between 5 and 480),
    attendees         jsonb not null default '[]',
    meet_url          text null,
    calendar_event_id text null,
    state             text not null default 'booked' check (state in ('booked', 'cancelled')),
    created_at        timestamptz not null,
    unique (id, studio_id),
    foreign key (person_id, studio_id) references app.sales_people (id, studio_id) on delete cascade,
    foreign key (rep_id, studio_id) references app.users (id, studio_id)
);
create index sales_meetings_person_idx on app.sales_meetings (person_id, at desc);
create index sales_meetings_rep_idx on app.sales_meetings (studio_id, rep_id, at);

alter table app.sales_meetings enable row level security;
alter table app.sales_meetings force row level security;
create policy owner_all on app.sales_meetings as permissive for all to xp_migrator using (true) with check (true);
create policy app_all on app.sales_meetings as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and exists (select 1 from app.sales_people p where p.id = person_id))
    with check (studio_id = (select app.sales_studio_id())
                and exists (select 1 from app.sales_people p where p.id = person_id));
grant select, insert, update, delete on app.sales_meetings to xp_app;
