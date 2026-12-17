-- Apollo de-duplication (18 Dec 2026): the keys an import finds people and companies by, and
-- what a rep changed by hand.
--
-- 1. Key functions, each the twin of a Rust function the importer uses (the DB test
--    `import_keys_agree_with_sql` holds both to one table of awkward inputs):
--    - app.sales_email_key: lower case, no `+tag`, Gmail without dots and googlemail.com as
--      gmail.com (domain::sales::imports::keys::email_key);
--    - app.sales_linkedin_key: `in/<name>` whatever the scheme, `www.`, country subdomain, query
--      or trailing slash (keys::linkedin_key);
--    - app.sales_company_name_key: a company name without case, punctuation and the legal ending
--      (merge::name_key);
--    - app.sales_site_domain: a website's host without scheme, `www.`, path or port
--      (merge::site_domain);
--    - app.sales_person_name_key: a person's name as its words, lower case
--      (keys::person_name_key).
--    They read only their argument (immutable), so they can stand in indexes. Case and letters
--    are read with the built-in Unicode collation `pg_c_utf8`, whatever the database's own
--    locale (a C locale would lower-case only A-Z, unlike Rust): the same on every server.
-- 2. Indexes on those keys, and on the Apollo person id, so a batch finds its people and
--    companies without reading the whole table. Under forced row security an index on a
--    function that is not leakproof is not used for a query of xp_app (as 0064 found for
--    LIKE), so two definer functions find the ids through the indexes, the 0064 way:
--    app.sales_people_by_keys and app.sales_companies_by_keys. They answer ids only, of the
--    caller's sales studio; the caller reads the rows under its own row security.
-- 3. Add lead's "already with the sales team" check (app.sales_person_taken, 0056) compares
--    emails by the same key, as the caller's own check does.
-- 4. sales_people.hand_edited: the fields a rep changed by hand (Edit, and the numbers), so an
--    import never fills back a value a rep cleared and an Undo never removes a lead a rep worked
--    on; sales_people.hand_removed_phones: numbers a rep deleted, never added back by an import.
--
-- Expand-only: new functions, indexes and not-null columns with a constant default (no table
-- rewrite, no backfill: an empty list is the truth for every existing lead). The one replaced
-- function keeps its arguments and answer; it only also sees `Anita.Rao@googlemail.com` in
-- `anitarao@gmail.com`.

------------------------------------------------------------------------------------------
-- 1. Keys
------------------------------------------------------------------------------------------
create function app.sales_email_key(p_email text) returns text
language plpgsql immutable parallel safe
as $$
declare
    v_e text := lower(btrim(p_email, E' \t\r\n') collate "pg_c_utf8");
    v_local text;
    v_domain text;
begin
    if v_e is null or strpos(v_e, '@') = 0 then
        return null;
    end if;
    v_local := split_part(split_part(v_e, '@', 1), '+', 1);
    v_domain := split_part(v_e, '@', 2);
    if v_local = '' or v_domain = '' then
        return null;
    end if;
    if v_domain in ('gmail.com', 'googlemail.com') then
        return replace(v_local, '.', '') || '@gmail.com';
    end if;
    return v_local || '@' || v_domain;
end
$$;

create function app.sales_linkedin_key(p_url text) returns text
language plpgsql immutable parallel safe
as $$
declare
    v_s text := lower(btrim(p_url, E' \t\r\n') collate "pg_c_utf8");
    v_host text;
    v_path text;
    v_parts text[];
begin
    if v_s is null then
        return null;
    end if;
    if strpos(v_s, '://') > 0 then
        v_s := substr(v_s, strpos(v_s, '://') + 3);
    end if;
    v_s := split_part(split_part(v_s, '?', 1), '#', 1);
    if strpos(v_s, '/') > 0 then
        v_host := substr(v_s, 1, strpos(v_s, '/') - 1);
        v_path := substr(v_s, strpos(v_s, '/') + 1);
    else
        v_host := v_s;
        v_path := '';
    end if;
    if v_host <> 'linkedin.com' and right(v_host, 13) <> '.linkedin.com' then
        return null;
    end if;
    v_parts := array_remove(string_to_array(v_path, '/'), '');
    if coalesce(array_length(v_parts, 1), 0) < 2 then
        return null;
    end if;
    if v_parts[1] = 'in' then
        return 'in/' || v_parts[2];
    end if;
    if v_parts[1] = 'pub' then
        return 'pub/' || array_to_string(v_parts[2:], '/');
    end if;
    return null;
end
$$;

create function app.sales_company_name_key(p_name text) returns text
language plpgsql immutable parallel safe
as $$
declare
    v_words text[];
    v_n int;
begin
    if p_name is null then
        return null;
    end if;
    v_words := array_remove(
        regexp_split_to_array(
            regexp_replace(lower(p_name collate "pg_c_utf8"), '[^[:alnum:]&]+', ' ', 'g'), '\s+'),
        '');
    loop
        v_n := coalesce(array_length(v_words, 1), 0);
        if v_n >= 3 and ((v_words[v_n - 1] = 'pvt' and v_words[v_n] = 'ltd')
                         or (v_words[v_n - 1] = 'private' and v_words[v_n] = 'limited')) then
            v_words := v_words[1:v_n - 2];
        elsif v_n >= 2 and v_words[v_n] in ('llp', 'inc', 'ltd', 'limited', 'pvt', 'private', 'llc') then
            v_words := v_words[1:v_n - 1];
        else
            exit;
        end if;
    end loop;
    return array_to_string(v_words, ' ');
end
$$;

create function app.sales_site_domain(p_website text) returns text
language plpgsql immutable parallel safe
as $$
declare
    v_w text := lower(btrim(p_website, E' \t\r\n') collate "pg_c_utf8");
    v_host text;
begin
    if v_w is null then
        return null;
    end if;
    if strpos(v_w, '://') > 0 then
        v_w := substr(v_w, strpos(v_w, '://') + 3);
    end if;
    v_host := split_part(split_part(split_part(v_w, '/', 1), '?', 1), '#', 1);
    v_host := regexp_replace(v_host, '^.*@', '');
    v_host := split_part(v_host, ':', 1);
    if left(v_host, 4) = 'www.' then
        v_host := substr(v_host, 5);
    end if;
    if strpos(v_host, '.') = 0 or strpos(v_host, ' ') > 0 then
        return null;
    end if;
    return v_host;
end
$$;

create function app.sales_person_name_key(p_name text) returns text
language sql immutable parallel safe
as $$
    select btrim(regexp_replace(lower(p_name collate "pg_c_utf8"), '[^[:alnum:]]+', ' ', 'g'))
$$;

grant execute on function app.sales_email_key(text) to xp_app;
grant execute on function app.sales_person_name_key(text) to xp_app;
grant execute on function app.sales_linkedin_key(text) to xp_app;
grant execute on function app.sales_company_name_key(text) to xp_app;
grant execute on function app.sales_site_domain(text) to xp_app;

------------------------------------------------------------------------------------------
-- 2. Indexes
------------------------------------------------------------------------------------------
create index sales_people_email_key_idx
    on app.sales_people (studio_id, app.sales_email_key(email::text));
create index sales_people_linkedin_key_idx
    on app.sales_people (studio_id, app.sales_linkedin_key(linkedin_url));
create index sales_people_apollo_person_idx
    on app.sales_people (studio_id, apollo_person_id) where apollo_person_id is not null;
create index companies_name_key_idx
    on app.companies (studio_id, app.sales_company_name_key(name));
create index companies_site_domain_idx
    on app.companies (studio_id, app.sales_site_domain(website));
create index sales_people_name_key_idx
    on app.sales_people (studio_id, app.sales_person_name_key(name));

-- The people of the caller's sales studio with one of these keys (normalised emails, LinkedIn
-- keys, name keys), through the indexes above. Ids only: the caller reads the people under its
-- own row security, so nobody it may not see is shown.
create function app.sales_people_by_keys(p_emails text[], p_linkedin text[], p_names text[])
returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p.id from app.sales_people p
    where (app.sales_has_cap('sales.use') or app.sales_import_access())
      and p.studio_id = app.sales_studio_id()
      and app.sales_email_key(p.email::text) = any (p_emails)
    union
    select p.id from app.sales_people p
    where (app.sales_has_cap('sales.use') or app.sales_import_access())
      and p.studio_id = app.sales_studio_id()
      and app.sales_linkedin_key(p.linkedin_url) = any (p_linkedin)
    union
    select p.id from app.sales_people p
    where (app.sales_has_cap('sales.use') or app.sales_import_access())
      and p.studio_id = app.sales_studio_id()
      and app.sales_person_name_key(p.name) = any (p_names)
$$;

-- The prospect companies of the caller's sales studio with this name key or this site's
-- domain, through the indexes above. Ids only, as above.
create function app.sales_companies_by_keys(p_name_key text, p_domain text)
returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select c.id from app.companies c
    where app.sales_import_access()
      and c.studio_id = app.sales_studio_id() and c.client_since is null
      and app.sales_company_name_key(c.name) = p_name_key
    union
    select c.id from app.companies c
    where app.sales_import_access()
      and p_domain is not null
      and c.studio_id = app.sales_studio_id() and c.client_since is null
      and app.sales_site_domain(c.website) = p_domain
$$;

revoke all on function app.sales_people_by_keys(text[], text[], text[]) from public;
revoke all on function app.sales_companies_by_keys(text, text) from public;
grant execute on function app.sales_people_by_keys(text[], text[], text[]) to xp_app;
grant execute on function app.sales_companies_by_keys(text, text) to xp_app;

------------------------------------------------------------------------------------------
-- 3. Add lead compares emails by their key
------------------------------------------------------------------------------------------
create or replace function app.sales_person_taken(p_email text, p_e164s text[]) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_has_cap('sales.use')
       and (
            (p_email is not null and p_email <> ''
             and exists (select 1 from app.sales_people p
                         where p.studio_id = app.sales_studio_id()
                           and app.sales_email_key(p.email::text) = app.sales_email_key(p_email)))
         or (coalesce(cardinality(p_e164s), 0) > 0
             and exists (select 1 from app.sales_phones ph
                         where ph.studio_id = app.sales_studio_id() and ph.valid
                           and ph.e164 = any (p_e164s)))
       )
$$;

------------------------------------------------------------------------------------------
-- 4. What a rep changed by hand
------------------------------------------------------------------------------------------
alter table app.sales_people
    add column hand_edited text[] not null default '{}',
    add column hand_removed_phones text[] not null default '{}';
