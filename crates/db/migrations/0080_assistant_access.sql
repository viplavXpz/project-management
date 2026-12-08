-- AI helper, Task 0 (design 5.5, 5.3): who may use the helper, and the studio's switch and limits.
--
--  1. `assistant.use` ("Use the AI helper", studio-only, studio-wide) for the built-in studio roles
--     of existing studios, as a new studio's seed gives it (`db::roles`): Lead and Artist, Admin
--     (whose set is every capability) and Freelancer (which shares Artist's list). Anyone marked
--     as a freelancer is refused by the API whatever their role. Client and custom roles are not
--     touched; custom roles get it in Roles.
--  2. `app.assistant_settings`: one row per studio, the on/off switch and the limits Admin > System
--     edits. No row means the defaults below (the helper off). Every active studio person reads
--     it (the panel needs the switch); only a holder of `settings.manage` writes it; nobody
--     deletes it through the app.
--
-- Numbers 0051-0062 belong to the CRM branch; this branch uses 0080-0083.

------------------------------------------------------------------------------------------
-- 1. The capability
------------------------------------------------------------------------------------------

-- Top-up: assistant.use for the built-in studio roles of existing studios.
insert into app.role_capabilities (role_id, studio_id, cap_key)
select r.id, r.studio_id, 'assistant.use'
from app.roles r
where r.is_builtin and r.builtin_key in ('admin', 'lead', 'artist', 'freelancer')
on conflict (role_id, cap_key) do nothing;

------------------------------------------------------------------------------------------
-- 2. The studio's helper settings
------------------------------------------------------------------------------------------

create table app.assistant_settings (
    studio_id       uuid primary key references app.studios (id),
    enabled         boolean not null default false,
    -- Messages one person may send in a day.
    daily_messages  integer not null default 100 check (daily_messages >= 0),
    -- The studio's monthly cap, in Gemini tokens (shown as approximate money).
    monthly_tokens  bigint not null default 20000000 check (monthly_tokens >= 0),
    -- When admins were last told the month passed 80% of the cap.
    warned_at       timestamptz,
    updated_by      uuid,
    updated_at      timestamptz not null default now(),
    foreign key (updated_by, studio_id) references app.users (id, studio_id)
);

alter table app.assistant_settings enable row level security;
alter table app.assistant_settings force row level security;
create policy owner_all on app.assistant_settings as permissive for all to xp_migrator
    using (true) with check (true);
-- Every active studio person of the studio reads it; clients never do.
create policy app_read on app.assistant_settings as permissive for select to xp_app
    using (studio_id = (select app.current_studio_id())
           and (select app.notify_context_is_studio()));
-- Only settings.manage creates and changes it, in the person's own studio.
create policy app_manage_insert on app.assistant_settings as permissive for insert to xp_app
    with check (studio_id = (select app.current_studio_id())
                and (select app.current_user_has_studio_cap('settings.manage')));
create policy app_manage_update on app.assistant_settings as permissive for update to xp_app
    using (studio_id = (select app.current_studio_id())
           and (select app.current_user_has_studio_cap('settings.manage')))
    with check (studio_id = (select app.current_studio_id())
                and (select app.current_user_has_studio_cap('settings.manage')));
grant select, insert, update on app.assistant_settings to xp_app;
