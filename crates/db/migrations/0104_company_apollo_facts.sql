-- The lead page's call brief (16 Dec 2026): the company facts Apollo's free contact search gives
-- (no credits: owner, 16 Dec), and the person's headline. Expand-only: the previous version
-- never reads or writes these columns or the function.
--
-- * app.companies: the company's LinkedIn, switchboard, founded year and its first NAICS and SIC
--   codes (the industry's words are read from them; Apollo's industry text is not in the free
--   answer). Its city and country stay in `location` and `country`. The table-level select of
--   0097 covers the new columns; xp_app still writes a company only through a definer function.
-- * app.sales_people: the person's own one-line summary (Apollo's `headline`). The table-level
--   grants of 0052 and the row policies cover it.
-- * app.company_import_facts: an import fills these facts (and the city and country) where the
--   company has none, never over what a person typed. The rule of company_import_fill (0097).

alter table app.companies
    add column linkedin_url text null,
    add column phone        text null,
    add column founded_year smallint null check (founded_year between 1600 and 2100),
    add column naics_code   text null check (naics_code ~ '^[0-9]{2,6}$'),
    add column sic_code     text null check (sic_code ~ '^[0-9]{2,4}$');

alter table app.sales_people
    add column headline text null;

-- An import's company facts: each filled where the company has none. A company that already has
-- them all is left alone (its updated_at too, so nobody editing it meets a "changed meanwhile").
create function app.company_import_facts(
    p_id uuid, p_location text, p_country text, p_linkedin_url text, p_phone text,
    p_founded_year integer, p_naics_code text, p_sic_code text, p_at timestamptz
) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v app.companies;
    n app.companies;
begin
    if v_studio is null or not app.sales_import_access() then
        raise exception 'company_not_allowed' using errcode = '42501';
    end if;
    select * into v from app.companies c where c.id = p_id and c.studio_id = v_studio for update;
    if not found then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    n := v;
    n.location := coalesce(nullif(btrim(v.location), ''), nullif(btrim(p_location), ''), v.location);
    n.country := coalesce(v.country, case when p_country ~ '^[A-Z]{2}$' then p_country::char(2) end);
    n.linkedin_url := coalesce(nullif(btrim(v.linkedin_url), ''), nullif(btrim(p_linkedin_url), ''),
                               v.linkedin_url);
    n.phone := coalesce(nullif(btrim(v.phone), ''), nullif(btrim(p_phone), ''), v.phone);
    n.founded_year := coalesce(v.founded_year,
                               case when p_founded_year between 1600 and 2100
                                    then p_founded_year::smallint end);
    n.naics_code := coalesce(v.naics_code, case when p_naics_code ~ '^[0-9]{2,6}$' then p_naics_code end);
    n.sic_code := coalesce(v.sic_code, case when p_sic_code ~ '^[0-9]{2,4}$' then p_sic_code end);
    if n is not distinct from v then
        return;
    end if;
    update app.companies
    set location = n.location, country = n.country, linkedin_url = n.linkedin_url, phone = n.phone,
        founded_year = n.founded_year, naics_code = n.naics_code, sic_code = n.sic_code,
        updated_at = p_at
    where id = p_id;
end
$$;
revoke all on function app.company_import_facts(uuid, text, text, text, text, integer, text, text, timestamptz) from public;
grant execute on function app.company_import_facts(uuid, text, text, text, text, integer, text, text, timestamptz) to xp_app;
