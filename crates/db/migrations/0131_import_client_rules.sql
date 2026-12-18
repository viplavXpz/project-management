-- Imports and clients, and people who moved company (owner's answers, 18 Dec 2026).
--
-- 1. app.sales_client_contact_keys: which of the given email keys (0123) belong to a client's
--    sign-in (app.client_users: invited or active, not deactivated). The importer holds such a
--    row for review. Definer, as the lookups of 0123: it answers only keys it was given, never
--    whose they are or at which client, and only to who may import.
-- 2. app.sales_companies_by_keys (0123) also answers a *client* company, only when both the
--    cleaned name and the site's domain are the same. A prospect still needs one of them, and a
--    client of the same name alone is still left out (the import makes a prospect, 0097).
-- 3. A review row can be decided as `move_company` (the person moved to the file's company):
--    the two checks of the decision word allow it.
--
-- Expand-only: a new function, the same function answering one more case, and two checks that
-- allow one more word (every stored row already satisfies them).

create function app.sales_client_contact_keys(p_emails text[]) returns setof text
language sql stable security definer
set search_path = app, pg_temp
as $$
    select distinct app.sales_email_key(u.email::text)
    from app.client_users c
    join app.users u on u.id = c.user_id and u.studio_id = c.studio_id
    where app.sales_import_access()
      and c.studio_id = app.sales_studio_id()
      and u.status <> 'deactivated'
      and app.sales_email_key(u.email::text) = any (p_emails)
$$;
revoke all on function app.sales_client_contact_keys(text[]) from public;
grant execute on function app.sales_client_contact_keys(text[]) to xp_app;

create or replace function app.sales_companies_by_keys(p_name_key text, p_domain text)
returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select c.id from app.companies c
    where app.sales_import_access()
      and c.studio_id = app.sales_studio_id()
      and app.sales_company_name_key(c.name) = p_name_key
      and (c.client_since is null or app.sales_site_domain(c.website) = p_domain)
    union
    select c.id from app.companies c
    where app.sales_import_access()
      and p_domain is not null
      and c.studio_id = app.sales_studio_id() and c.client_since is null
      and app.sales_site_domain(c.website) = p_domain
$$;

alter table app.sales_import_rows drop constraint sales_import_rows_decision_check;
alter table app.sales_import_rows add constraint sales_import_rows_decision_check
    check (decision in ('merge', 'create', 'skip', 'mark_repeat', 'move_company'));
alter table app.sales_import_memory drop constraint sales_import_memory_decision_check;
alter table app.sales_import_memory add constraint sales_import_memory_decision_check
    check (decision in ('merge', 'create', 'skip', 'mark_repeat', 'move_company'));
