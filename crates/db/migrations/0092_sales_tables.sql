-- Sales tables (13 Dec 2026): People, Companies and Today as real tables. Expand-only: the
-- previous version runs on this unchanged (it never reads or writes these tables, and it
-- reads a timeline entry of the new kind as any text entry).
--
-- 1. app.sales_views: a person's saved views and the team's (owner null). A view is a small
--    checked JSON document (columns, sort, filters); filters run as the caller, so a view never
--    grants rows.
-- 2. app.sales_view_last: the view a person used last, per table (read back through the views
--    the person can see, so a deleted view reads as none; no foreign key).
-- 3. app.sales_bulk_edits: one row per bulk change, with the values before, for Undo within a
--    day. Purged by the sales jobs' hourly purge (app.sales_bulk_edit_purge).
-- 4. The timeline gets one more kind, 'change' (a company, list or follow-up edited in a cell).
-- 5. Indexes for the default sorts (name; added on). The other sort columns are sorted from
--    the caller's own rows (top-N), which a rep's few thousand leads and the sales lead's
--    50,000 serve without an index of their own.

create table app.sales_views (
    id          uuid primary key default uuidv7(),
    studio_id   uuid not null references app.studios (id),
    -- Null: a team view (shared by the sales lead).
    owner_id    uuid null,
    table_name  text not null check (table_name in ('people', 'companies', 'today')),
    name        text not null check (char_length(btrim(name)) between 1 and 60),
    view        jsonb not null,
    position    integer not null default 0,
    -- The team view a person with no saved choice starts on (at most one per table).
    starts_here boolean not null default false,
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now(),
    foreign key (owner_id, studio_id) references app.users (id, studio_id),
    check (not starts_here or owner_id is null)
);
create unique index sales_views_own_name_idx
    on app.sales_views (studio_id, owner_id, table_name, lower(btrim(name)))
    where owner_id is not null;
create unique index sales_views_team_name_idx
    on app.sales_views (studio_id, table_name, lower(btrim(name)))
    where owner_id is null;
create unique index sales_views_starts_here_idx
    on app.sales_views (studio_id, table_name)
    where starts_here;
create index sales_views_owner_idx on app.sales_views (studio_id, table_name, owner_id, position);

create table app.sales_view_last (
    user_id    uuid not null,
    studio_id  uuid not null references app.studios (id),
    table_name text not null check (table_name in ('people', 'companies', 'today')),
    view_id    uuid null,
    updated_at timestamptz not null default now(),
    primary key (user_id, table_name),
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);

create table app.sales_bulk_edits (
    id         uuid primary key default uuidv7(),
    studio_id  uuid not null references app.studios (id),
    user_id    uuid not null,
    at         timestamptz not null,
    expires_at timestamptz not null,
    -- status, follow_up, owner or list
    kind       text not null check (kind in ('status', 'follow_up', 'owner', 'list')),
    -- What was asked (the change as sent).
    change     jsonb not null default '{}'::jsonb,
    requested  integer not null,
    changed    integer not null,
    -- The rows changed: their values before, and their updated_at after (Undo is refused when
    -- any of them changed again).
    rows       jsonb not null default '[]'::jsonb,
    undone_at  timestamptz null,
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);
create index sales_bulk_edits_user_idx on app.sales_bulk_edits (user_id, at desc);
create index sales_bulk_edits_expires_idx on app.sales_bulk_edits (expires_at);

-- Row rules.
alter table app.sales_views enable row level security;
alter table app.sales_views force row level security;
alter table app.sales_view_last enable row level security;
alter table app.sales_view_last force row level security;
alter table app.sales_bulk_edits enable row level security;
alter table app.sales_bulk_edits force row level security;

create policy owner_all on app.sales_views      as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_view_last  as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_bulk_edits as permissive for all to xp_migrator using (true) with check (true);

-- Views: a person reads their own and the team's; writes their own, and the team's with the
-- sales settings right (moving a view between personal and team needs both sides).
create policy app_select on app.sales_views as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.use')))
           and (owner_id is null or owner_id = (select app.current_user_id())));
create policy app_write on app.sales_views as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((owner_id = (select app.current_user_id()) and (select app.sales_has_cap('sales.use')))
                or (owner_id is null and (select app.sales_has_cap('sales.settings')))))
    with check (studio_id = (select app.sales_studio_id())
                and ((owner_id = (select app.current_user_id()) and (select app.sales_has_cap('sales.use')))
                     or (owner_id is null and (select app.sales_has_cap('sales.settings')))));

create policy app_all on app.sales_view_last as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and user_id = (select app.current_user_id()))
    with check (studio_id = (select app.sales_studio_id())
                and user_id = (select app.current_user_id()));

create policy app_all on app.sales_bulk_edits as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and user_id = (select app.current_user_id()))
    with check (studio_id = (select app.sales_studio_id())
                and user_id = (select app.current_user_id()));

grant select, insert, update, delete on app.sales_views to xp_app;
grant select, insert, update, delete on app.sales_view_last to xp_app;
grant select, insert, update, delete on app.sales_bulk_edits to xp_app;

-- The hourly purge: bulk edits past their day (nobody can undo them any more). Definer, as the
-- purge runs with no person's context. Deletes only expired rows; returns how many.
create function app.sales_bulk_edit_purge(p_before timestamptz) returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_n integer;
begin
    delete from app.sales_bulk_edits where expires_at < least(p_before, now());
    get diagnostics v_n = row_count;
    return v_n;
end
$$;
revoke all on function app.sales_bulk_edit_purge(timestamptz) from public;
grant execute on function app.sales_bulk_edit_purge(timestamptz) to xp_app;

-- A new kind of timeline entry: a company, list or follow-up date changed in a table cell.
alter table app.sales_timeline drop constraint sales_timeline_kind_check;
alter table app.sales_timeline add constraint sales_timeline_kind_check check (kind in
    ('note', 'status', 'owner', 'import', 'meeting', 'whatsapp', 'email', 'call', 'onboarded', 'change'));

-- The default sorts (People and Companies by name, keyset on (name, id); People by added on).
-- (studio_id, lower(name), id) on sales_people and on sales_companies already exist since 0056
-- (sales_people_name_sort_idx, sales_companies_name_sort_idx): only the created_at sort is new.
create index sales_people_created_sort_idx on app.sales_people (studio_id, created_at, id);
