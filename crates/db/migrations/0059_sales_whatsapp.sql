-- Sales CRM, lane D (design §8.4, §8.6): WhatsApp messages, templates and the Inbox.
--
-- * sales_wa_templates: the approved templates reps may send (per studio).
-- * sales_wa_messages: the thread of a person, both directions. Visible through the person.
-- * sales_wa_pending_status: a delivery status that reached us before the message it belongs
--   to was saved (Meta can be faster than our own write); applied when the message is saved.
-- * sales_inbox_undo: the 8-second Undo after Done.
-- * Definer functions for what row-level security cannot show a rep: unassigned Inbox rows and
--   Claim (only one rep can claim), and "is this number a portal user" for the webhook.

------------------------------------------------------------------------------------------
-- Templates
------------------------------------------------------------------------------------------
create table app.sales_wa_templates (
    id          uuid primary key default uuidv7(),
    studio_id   uuid not null references app.studios (id),
    name        text not null check (name ~ '^[a-z0-9_]{1,255}$'),
    language    text not null default 'en' check (language ~ '^[A-Za-z_]{2,8}$'),
    label       text not null check (btrim(label) <> ''),
    preview     text not null default '',
    -- What each body parameter is filled with, in order: first_name | company | rep_name.
    params      text[] not null default '{}' check (params <@ array['first_name', 'company', 'rep_name']),
    -- Meta's name of each parameter for templates made with named parameters; empty = by position.
    param_names text[] not null default '{}',
    active      boolean not null default true,
    position    int not null default 100,
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now(),
    unique (studio_id, name),
    unique (id, studio_id),
    check (cardinality(param_names) = 0 or cardinality(param_names) = cardinality(params))
);

-- The two templates of the old CRM, for every studio made later (sales_seed_studio is frozen
-- after Wave 0, so a trigger does it) and, at the end of this file, for the studios that exist.
create function app.sales_wa_seed_on_studio() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.sales_wa_templates (studio_id, name, language, label, preview, params, param_names, position)
    values
        (new.id, 'intro', 'en', 'Intro',
         'Our introduction to {first_name} at {company}, signed {rep_name}.',
         array['first_name', 'company', 'rep_name'], '{}', 10),
        (new.id, 'cgi_call_followup', 'en', 'CGI call follow-up',
         'A follow-up after a call, to {first_name}, signed {rep_name}.',
         array['first_name', 'rep_name'], array['customer_name', 'sender_name'], 20)
    on conflict (studio_id, name) do nothing;
    return new;
end
$$;
revoke all on function app.sales_wa_seed_on_studio() from public;
grant execute on function app.sales_wa_seed_on_studio() to xp_app;
create trigger sales_wa_seed_on_studio after insert on app.studios
    for each row execute function app.sales_wa_seed_on_studio();

------------------------------------------------------------------------------------------
-- Messages
------------------------------------------------------------------------------------------
create table app.sales_wa_messages (
    id            uuid primary key default uuidv7(),
    studio_id     uuid not null references app.studios (id),
    person_id     uuid not null,
    direction     text not null check (direction in ('in', 'out')),
    body          text not null default '',
    template      text null,
    attachment_id uuid null,
    -- Meta's id. Null while an outgoing message is not yet accepted, and for one that failed.
    wa_message_id text null,
    status        text not null default 'queued' check (status in ('queued', 'sent', 'delivered', 'read', 'failed')),
    error         text null,
    sent_by       uuid null,
    at            timestamptz not null,
    twenty_id     text null,
    -- The caller's Idempotency-Key of a send: the same key sends once.
    idem_key      text null check (idem_key is null or length(idem_key) <= 200),
    created_at    timestamptz not null default now(),
    unique (id, studio_id),
    check (direction = 'out' or sent_by is null),
    foreign key (person_id, studio_id) references app.sales_people (id, studio_id) on delete cascade,
    foreign key (attachment_id, studio_id) references app.sales_attachments (id, studio_id) on delete set null (attachment_id),
    foreign key (sent_by, studio_id) references app.users (id, studio_id)
);
create unique index sales_wa_messages_wa_id_idx on app.sales_wa_messages (studio_id, wa_message_id)
    where wa_message_id is not null;
create unique index sales_wa_messages_idem_idx on app.sales_wa_messages (studio_id, sent_by, idem_key)
    where idem_key is not null;
create index sales_wa_messages_thread_idx on app.sales_wa_messages (person_id, at desc, id desc);
create index sales_wa_messages_inbound_idx on app.sales_wa_messages (person_id, at desc) where direction = 'in';
create unique index sales_wa_messages_twenty_idx on app.sales_wa_messages (studio_id, twenty_id)
    where twenty_id is not null;

create table app.sales_wa_pending_status (
    studio_id     uuid not null references app.studios (id),
    wa_message_id text not null,
    status        text not null check (status in ('sent', 'delivered', 'read', 'failed')),
    error         text null,
    at            timestamptz not null,
    primary key (studio_id, wa_message_id, status)
);
create index sales_wa_pending_status_at_idx on app.sales_wa_pending_status (at);

create table app.sales_inbox_undo (
    token      uuid primary key default gen_random_uuid(),
    studio_id  uuid not null references app.studios (id),
    person_id  uuid not null,
    user_id    uuid not null,
    -- The flags Done cleared: {"whatsapp": {"at": ..., "last": ...}, ..., "preview": ...}
    snapshot   jsonb not null,
    expires_at timestamptz not null,
    foreign key (person_id, studio_id) references app.sales_people (id, studio_id) on delete cascade,
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);
create index sales_inbox_undo_expires_idx on app.sales_inbox_undo (expires_at);

------------------------------------------------------------------------------------------
-- Row-level security
------------------------------------------------------------------------------------------
alter table app.sales_wa_templates enable row level security;
alter table app.sales_wa_templates force row level security;
alter table app.sales_wa_messages enable row level security;
alter table app.sales_wa_messages force row level security;
alter table app.sales_wa_pending_status enable row level security;
alter table app.sales_wa_pending_status force row level security;
alter table app.sales_inbox_undo enable row level security;
alter table app.sales_inbox_undo force row level security;

create policy owner_all on app.sales_wa_templates      as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_wa_messages       as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_wa_pending_status as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_inbox_undo        as permissive for all to xp_migrator using (true) with check (true);

-- Templates: every sales user reads them; the sales settings capability writes them.
create policy app_select on app.sales_wa_templates as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.use'))));
create policy app_write on app.sales_wa_templates as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id()) and (select app.sales_has_cap('sales.settings')))
    with check (studio_id = (select app.sales_studio_id()) and (select app.sales_has_cap('sales.settings')));

-- Messages: through the person.
create policy app_all on app.sales_wa_messages as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and exists (select 1 from app.sales_people p where p.id = person_id))
    with check (studio_id = (select app.sales_studio_id())
                and exists (select 1 from app.sales_people p where p.id = person_id));

-- Statuses that came early: written by the webhook (system context) and read and removed by
-- whoever saves the message.
create policy app_all on app.sales_wa_pending_status as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.use'))))
    with check (studio_id = (select app.sales_studio_id())
                and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.use'))));

-- Undo tokens: the rep who pressed Done, for a person they still see.
create policy app_all on app.sales_inbox_undo as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and user_id = (select app.current_user_id())
           and exists (select 1 from app.sales_people p where p.id = person_id))
    with check (studio_id = (select app.sales_studio_id())
                and user_id = (select app.current_user_id())
                and exists (select 1 from app.sales_people p where p.id = person_id));

grant select, insert, update, delete on app.sales_wa_templates to xp_app;
grant select, insert, update, delete on app.sales_wa_messages to xp_app;
grant select, insert, update, delete on app.sales_wa_pending_status to xp_app;
grant select, insert, update, delete on app.sales_inbox_undo to xp_app;

------------------------------------------------------------------------------------------
-- Definer functions
------------------------------------------------------------------------------------------
-- Is the number a portal user's (a client or a staff member)? For the webhook, in the sales
-- system context only: the studio comes from the context, never from the caller.
create function app.sales_wa_portal_user(p_e164 text) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1 from app.users u
        where u.studio_id = app.sales_system_studio()
          and u.phone = p_e164
          and u.status = 'active')
$$;

-- May the context user see an Inbox row of this owner under `p_filter`?
-- usual = mine + unassigned; mine; unassigned; all (needs sales.see_all).
create function app.sales_inbox_visible(p_filter text, p_owner uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_has_cap('sales.use') and coalesce(
        case p_filter
            when 'mine' then p_owner = app.current_user_id()
            when 'unassigned' then p_owner is null
            when 'all' then app.sales_sees_all()
            else p_owner = app.current_user_id() or p_owner is null
        end, false)
$$;

-- The Inbox: people with something waiting, oldest wait first, one page at a time after the
-- keyset (p_after, p_after_id). p_channel narrows to one channel and orders by its wait.
create function app.sales_inbox_rows(
    p_filter text, p_channel text, p_after timestamptz, p_after_id uuid, p_limit int)
returns table (
    person_id uuid, name text, company_name text, owner_id uuid,
    needs_whatsapp_at timestamptz, needs_email_at timestamptz, needs_call_at timestamptz,
    needs_whatsapp_last_at timestamptz, needs_email_last_at timestamptz, needs_call_last_at timestamptz,
    needs_preview text, waiting_since timestamptz,
    do_not_contact boolean, whatsapp_opt_out boolean,
    main_phone_id uuid, main_phone text, main_phone_valid boolean)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p.id, p.name, c.name, p.owner_id,
           p.needs_whatsapp_at, p.needs_email_at, p.needs_call_at,
           p.needs_whatsapp_last_at, p.needs_email_last_at, p.needs_call_last_at,
           p.needs_preview, w.since,
           p.do_not_contact, p.whatsapp_opt_out, ph.id, ph.e164, ph.valid
    from app.sales_people p
    left join app.sales_companies c on c.id = p.company_id
    left join app.sales_phones ph on ph.person_id = p.id and ph.is_main
    cross join lateral (
        select case p_channel
                   when 'whatsapp' then p.needs_whatsapp_at
                   when 'email' then p.needs_email_at
                   when 'call' then p.needs_call_at
                   else least(p.needs_whatsapp_at, p.needs_email_at, p.needs_call_at)
               end as since) w
    where p.studio_id = app.sales_studio_id()
      and (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null)
      and w.since is not null
      and app.sales_inbox_visible(p_filter, p.owner_id)
      and (p_after is null or (w.since, p.id) > (p_after, p_after_id))
    order by w.since, p.id
    limit least(greatest(coalesce(p_limit, 50), 1), 100)
$$;

create function app.sales_inbox_count(p_filter text) returns integer
language sql stable security definer
set search_path = app, pg_temp
as $$
    select count(*)::integer
    from app.sales_people p
    where p.studio_id = app.sales_studio_id()
      and (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null)
      and app.sales_inbox_visible(p_filter, p.owner_id)
$$;

-- Is this an unassigned person with something waiting (an Inbox row anyone who uses sales may
-- claim)? Sending or Done on such a row answers "claim first".
create function app.sales_inbox_claimable(p_person uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_has_cap('sales.use') and exists (
        select 1 from app.sales_people p
        where p.id = p_person and p.studio_id = app.sales_studio_id() and p.owner_id is null
          and (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null))
$$;

-- Claim an unassigned Inbox row (and its company, with everyone there). The row is locked, so
-- when two reps press Claim together one wins and the other is told. Answers
-- {"result": "claimed" | "mine" | "already_claimed" | "not_found", "moved": [person ids]}.
create function app.sales_inbox_claim(p_person uuid, p_now timestamptz) returns jsonb
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_me      uuid := app.current_user_id();
    v_studio  uuid := app.sales_studio_id();
    v_company uuid;
    v_owner   uuid;
    v_flagged boolean;
    v_moved   uuid[];
begin
    if v_me is null or not app.sales_has_cap('sales.use') then
        return jsonb_build_object('result', 'not_found', 'moved', '[]'::jsonb);
    end if;
    select p.company_id into v_company
    from app.sales_people p where p.id = p_person and p.studio_id = v_studio;
    if not found then
        return jsonb_build_object('result', 'not_found', 'moved', '[]'::jsonb);
    end if;
    -- Always the company first, then the person: two claims in one company cannot deadlock.
    if v_company is not null then
        perform 1 from app.sales_companies c where c.id = v_company for update;
    end if;
    select p.owner_id,
           (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null)
    into v_owner, v_flagged
    from app.sales_people p where p.id = p_person and p.studio_id = v_studio for update;
    if not found then
        return jsonb_build_object('result', 'not_found', 'moved', '[]'::jsonb);
    end if;
    if v_owner = v_me then
        return jsonb_build_object('result', 'mine', 'moved', '[]'::jsonb);
    end if;
    -- A person nobody has flagged is not an Inbox row: nothing to claim, nothing to learn.
    if not v_flagged then
        return jsonb_build_object('result', 'not_found', 'moved', '[]'::jsonb);
    end if;
    if v_owner is not null then
        return jsonb_build_object('result', 'already_claimed', 'moved', '[]'::jsonb);
    end if;
    if v_company is not null then
        update app.sales_companies set owner_id = v_me, updated_at = p_now
        where id = v_company and owner_id is null;
        with moved as (
            update app.sales_people set owner_id = v_me, updated_at = p_now
            where company_id = v_company and owner_id is null returning id)
        select coalesce(array_agg(id), '{}') into v_moved from moved;
    else
        update app.sales_people set owner_id = v_me, updated_at = p_now where id = p_person;
        v_moved := array[p_person];
    end if;
    return jsonb_build_object('result', 'claimed', 'moved', to_jsonb(v_moved));
end
$$;

do $$
declare f text;
begin
    foreach f in array array[
        'app.sales_wa_portal_user(text)',
        'app.sales_inbox_visible(text, uuid)',
        'app.sales_inbox_rows(text, text, timestamptz, uuid, int)',
        'app.sales_inbox_count(text)',
        'app.sales_inbox_claimable(uuid)',
        'app.sales_inbox_claim(uuid, timestamptz)']
    loop
        execute format('revoke all on function %s from public', f);
        execute format('grant execute on function %s to xp_app', f);
    end loop;
end
$$;

-- Templates for the studios that exist now.
insert into app.sales_wa_templates (studio_id, name, language, label, preview, params, param_names, position)
select s.id, t.name, 'en', t.label, t.preview, t.params, t.param_names, t.position
from app.studios s
cross join (values
    ('intro', 'Intro', 'Our introduction to {first_name} at {company}, signed {rep_name}.',
     array['first_name', 'company', 'rep_name'], '{}'::text[], 10),
    ('cgi_call_followup', 'CGI call follow-up', 'A follow-up after a call, to {first_name}, signed {rep_name}.',
     array['first_name', 'rep_name'], array['customer_name', 'sender_name'], 20)
) as t(name, label, preview, params, param_names, position)
on conflict (studio_id, name) do nothing;
