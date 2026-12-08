-- AI helper, Task 3.1 (design 5.3): change cards.
--
-- `app.assistant_cards`: what the model proposed in one turn, stored by the server and shown to
-- the person who asked. `lines` are the card's lines (`domain::assistant::card::CardLine`: the
-- change tool, its arguments, the server's words and warning). A card lives 30 minutes
-- (`expires_at`), is confirmed once (`state` moves `open` -> `applying` -> `done`, or
-- `cancelled`), and keeps what became of each line (`outcomes`, Task 3.2).
--
-- Only its maker sees or changes it: the person (`user_id`) in their own studio. Nobody deletes
-- it through the app.

create table app.assistant_cards (
    id          uuid primary key,
    studio_id   uuid not null references app.studios (id),
    user_id     uuid not null,
    lines       jsonb not null check (jsonb_typeof(lines) = 'array'),
    state       text not null default 'open'
                check (state in ('open', 'applying', 'done', 'cancelled')),
    created_at  timestamptz not null,
    expires_at  timestamptz not null check (expires_at > created_at),
    outcomes    jsonb,
    foreign key (user_id, studio_id) references app.users (id, studio_id)
);
create index assistant_cards_user_idx on app.assistant_cards (user_id, created_at);

alter table app.assistant_cards enable row level security;
alter table app.assistant_cards force row level security;
create policy owner_all on app.assistant_cards as permissive for all to xp_migrator
    using (true) with check (true);
-- The maker's own cards, in their own studio; nobody else's.
create policy app_own_read on app.assistant_cards as permissive for select to xp_app
    using (user_id = (select app.current_user_id())
           and studio_id = (select app.current_studio_id()));
create policy app_own_insert on app.assistant_cards as permissive for insert to xp_app
    with check (user_id = (select app.current_user_id())
                and studio_id = (select app.current_studio_id()));
create policy app_own_update on app.assistant_cards as permissive for update to xp_app
    using (user_id = (select app.current_user_id())
           and studio_id = (select app.current_studio_id()))
    with check (user_id = (select app.current_user_id())
                and studio_id = (select app.current_studio_id()));
grant select, insert, update on app.assistant_cards to xp_app;
