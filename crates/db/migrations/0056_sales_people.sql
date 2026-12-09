-- Sales CRM, lane A (people, companies, the person page): search and sort indexes, and the two
-- narrow "already with the sales team" checks.
--
-- A rep must never learn that another rep's record exists (design §5). The create screens first
-- look for a duplicate among the records the caller can see (that answer names it), and only
-- when there is none ask these functions whether someone else already holds the key. They answer
-- a bare yes or no for the caller's own studio and for a caller who holds sales.use: no id, no
-- name, no owner.

------------------------------------------------------------------------------------------
-- Indexes
------------------------------------------------------------------------------------------
-- People are listed by name, keyset-paged: (lower(name), id).
create index sales_people_name_sort_idx on app.sales_people (studio_id, lower(name), id);
create index sales_people_owner_sort_idx on app.sales_people (studio_id, owner_id, lower(name), id);
-- Search by email and by part of a number.
create index sales_people_email_trgm on app.sales_people
    using gin (lower(email::text) public.gin_trgm_ops);
create index sales_phones_e164_trgm on app.sales_phones using gin (e164 public.gin_trgm_ops);
-- Companies: by exact (case-insensitive) name for the duplicate check, and listed by name.
create index sales_companies_name_sort_idx on app.sales_companies (studio_id, lower(name), id);
create index sales_companies_owner_sort_idx on app.sales_companies (studio_id, owner_id, lower(name), id);

------------------------------------------------------------------------------------------
-- "Already with the sales team"
------------------------------------------------------------------------------------------
-- True when somebody in the caller's studio already has this email or any of these numbers on a
-- person. Reads past row-level security on purpose, and says nothing else.
create function app.sales_person_taken(p_email text, p_e164s text[]) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_has_cap('sales.use')
       and (
            (p_email is not null and p_email <> ''
             and exists (select 1 from app.sales_people p
                         where p.studio_id = app.sales_studio_id() and p.email = p_email::public.citext))
         or (coalesce(cardinality(p_e164s), 0) > 0
             and exists (select 1 from app.sales_phones ph
                         where ph.studio_id = app.sales_studio_id() and ph.valid
                           and ph.e164 = any (p_e164s)))
       )
$$;

-- True when a company of this name (letter case ignored; names are stored trimmed, single-spaced).
create function app.sales_company_taken(p_name text) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_has_cap('sales.use')
       and exists (select 1 from app.sales_companies c
                   where c.studio_id = app.sales_studio_id()
                     and lower(c.name) = lower(p_name))
$$;

revoke all on function app.sales_person_taken(text, text[]) from public;
revoke all on function app.sales_company_taken(text) from public;
grant execute on function app.sales_person_taken(text, text[]) to xp_app;
grant execute on function app.sales_company_taken(text) to xp_app;
