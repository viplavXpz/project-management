-- The helper drafts whole projects (AI helper plan, Phase 3, 17 Dec 2026).
--
-- `app.assistant_drafts`: a new-project draft the helper filled in from what a person described,
-- stored by the server for that person and opened by its id on the Create screen
-- (`GET /api/projects/draft/{id}`), so nothing of it goes in a web address. Nothing is created
-- from it until the person presses Create there.
--
-- - `named`: the draft as the model gave it (people, template and company by name), which the
--   helper is reminded of in the rest of the conversation.
-- - `draft`: the same draft resolved to ids as the person (`api::draft::ProjectDraft`).
-- - `notes`: what of `named` was not used, and why (a name that fits two people, a contact the
--   person never typed, ...).
-- - `helper_fields`: the parts of the draft the helper filled in, which the Create screen marks.
-- - `project_id`: the project the person created from it, once they have (no foreign key: the
--   draft only remembers it).
--
-- A draft lives a day (`expires_at`). Like the change cards (0082), only its maker reads or
-- changes it: the person (`user_id`) in their own studio. Nobody deletes it through the app.
-- Expand-only: a new table, nothing else changes.

create table app.assistant_drafts (
    id            uuid primary key,
    studio_id     uuid not null references app.studios (id),
    user_id       uuid not null,
    named         jsonb not null check (jsonb_typeof(named) = 'object'),
    draft         jsonb not null check (jsonb_typeof(draft) = 'object'),
    notes         jsonb not null default '[]'::jsonb check (jsonb_typeof(notes) = 'array'),
    helper_fields jsonb not null default '[]'::jsonb
                  check (jsonb_typeof(helper_fields) = 'array'),
    created_at    timestamptz not null,
    expires_at    timestamptz not null check (expires_at > created_at),
    project_id    uuid,
    foreign key (user_id, studio_id) references app.users (id, studio_id)
);
create index assistant_drafts_user_idx on app.assistant_drafts (user_id, created_at);

alter table app.assistant_drafts enable row level security;
alter table app.assistant_drafts force row level security;
create policy owner_all on app.assistant_drafts as permissive for all to xp_migrator
    using (true) with check (true);
-- The maker's own drafts, in their own studio; nobody else's.
create policy app_own_read on app.assistant_drafts as permissive for select to xp_app
    using (user_id = (select app.current_user_id())
           and studio_id = (select app.current_studio_id()));
create policy app_own_insert on app.assistant_drafts as permissive for insert to xp_app
    with check (user_id = (select app.current_user_id())
                and studio_id = (select app.current_studio_id()));
create policy app_own_update on app.assistant_drafts as permissive for update to xp_app
    using (user_id = (select app.current_user_id())
           and studio_id = (select app.current_studio_id()))
    with check (user_id = (select app.current_user_id())
                and studio_id = (select app.current_studio_id()));
grant select, insert on app.assistant_drafts to xp_app;
-- Only the project made from it is ever written after it is stored.
grant update (project_id) on app.assistant_drafts to xp_app;
