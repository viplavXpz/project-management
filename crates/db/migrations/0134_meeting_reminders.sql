-- Automatic meeting reminders to the lead, on WhatsApp and by email (owner, 22 Dec 2026).
--
-- * sales_meeting_reminders: one row per reminder and channel of a meeting: when it is due and
--   what became of it. The sales job `meeting.send_reminder` sends a row.
-- * WhatsApp templates may take the meeting's time and link and the two addresses; the two reminder templates are
--   listed, switched off until Meta has approved them.
-- * An email template "Meeting reminder".
--
-- Expand-only: the release before reads none of this. The two WhatsApp rows are switched off, so
-- it never offers them.
--
-- The schedule itself is the studio setting "meeting.reminders" (app.sales_settings).

------------------------------------------------------------------------------------------
-- Reminders of a meeting
------------------------------------------------------------------------------------------
create table app.sales_meeting_reminders (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    meeting_id   uuid not null,
    -- The reminder of the schedule it comes from.
    reminder_key text not null check (length(reminder_key) between 1 and 40),
    channel      text not null check (channel in ('whatsapp', 'email')),
    -- "3 days before, at 10:00", as the schedule said when it was set up.
    label        text not null default '',
    due_at       timestamptz not null,
    -- The meeting's time it was worked out for.
    meeting_at   timestamptz not null,
    state        text not null default 'pending'
                 check (state in ('pending', 'sending', 'sent', 'skipped', 'failed', 'cancelled')),
    -- Why it was skipped, failed or cancelled.
    reason       text null check (reason is null or length(reason) <= 500),
    created_at   timestamptz not null,
    updated_at   timestamptz not null,
    unique (meeting_id, reminder_key, channel),
    foreign key (meeting_id, studio_id) references app.sales_meetings (id, studio_id) on delete cascade
);
create index sales_meeting_reminders_studio_idx on app.sales_meeting_reminders (studio_id, state, due_at);

alter table app.sales_meeting_reminders enable row level security;
alter table app.sales_meeting_reminders force row level security;
create policy owner_all on app.sales_meeting_reminders as permissive for all to xp_migrator using (true) with check (true);
-- Seen and written through the meeting (and so through the person).
create policy app_all on app.sales_meeting_reminders as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and exists (select 1 from app.sales_meetings m where m.id = meeting_id))
    with check (studio_id = (select app.sales_studio_id())
                and exists (select 1 from app.sales_meetings m where m.id = meeting_id));
grant select, insert, update, delete on app.sales_meeting_reminders to xp_app;

------------------------------------------------------------------------------------------
-- Templates
------------------------------------------------------------------------------------------
alter table app.sales_wa_templates drop constraint sales_wa_templates_params_check;
alter table app.sales_wa_templates add constraint sales_wa_templates_params_check
    check (params <@ array['first_name', 'company', 'rep_name', 'lead_email', 'rep_email',
                           'meeting_at', 'meeting_when', 'meet_link']);

-- What every studio gets: here for the studios there are, by trigger for new ones.
create function app.sales_reminder_templates(p_studio uuid) returns void
language sql volatile security definer
set search_path = app, pg_temp
as $$
    insert into app.sales_wa_templates (studio_id, name, language, label, preview, params, active, position)
    values
        (p_studio, 'meeting_reminder', 'en', 'Meeting reminder',
         'Hi {{first_name}}, just a quick reminder about our meeting scheduled for {{meeting_at}}. Hope you have received the meeting invite sent to {{lead_email}}. Sharing the meeting link here as well for easy reference: {{meet_link}}. We look forward to connecting with you. See you then! {{rep_name}}, Xperienz',
         array['first_name', 'meeting_at', 'lead_email', 'meet_link', 'rep_name'], false, 30),
        (p_studio, 'meeting_reminder_no_link', 'en', 'Meeting reminder, no video link',
         'Hi {{first_name}}, just a quick reminder about our meeting scheduled for {{meeting_at}}. Hope you have received the meeting invite sent to {{lead_email}}. We look forward to connecting with you. See you then! {{rep_name}}, Xperienz',
         array['first_name', 'meeting_at', 'lead_email', 'rep_name'], false, 40)
    on conflict (studio_id, name) do nothing;

    insert into app.sales_email_templates (studio_id, kind, name, subject, body)
    values (p_studio, 'email', 'Meeting reminder', 'Our meeting on {{meeting_day}}',
            E'Hi {{first_name|there}},\n\nThis is a reminder that our meeting is {{meeting_when}}.\n\n{{meet_link|}}\n\nIf you need to change the time, just reply to this email.\n\n{{rep_name}}')
    on conflict (studio_id, name) do nothing;
$$;
revoke all on function app.sales_reminder_templates(uuid) from public;

create function app.sales_reminder_seed_studio() returns trigger
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
begin
    perform app.sales_reminder_templates(new.id);
    return new;
end
$$;
revoke all on function app.sales_reminder_seed_studio() from public;
-- A trigger; as with the other sales triggers, xp_app may execute it (it cannot be called directly).
grant execute on function app.sales_reminder_seed_studio() to xp_app;
create trigger sales_reminder_seed_studio after insert on app.studios
    for each row execute function app.sales_reminder_seed_studio();

select app.sales_reminder_templates(s.id) from app.studios s;
