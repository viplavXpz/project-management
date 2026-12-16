-- Company facts (0104), part two (16 Dec 2026, the owner's answers on the lead page):
--
-- * app.company_merge (0097) carries the facts across a merge: the surviving company's own
--   value when it has one, else the merged one's. The rest of the function is as 0097 wrote it.
-- * app.company_facts_set: a person edits the company's LinkedIn, switchboard and founded year
--   on the company page, under the rule of company_details (company_require 'details': an
--   Admin, the sales lead, or a rep who reaches the company through sales). The industry a
--   person types is the sales part's segment (company_sales_set), which wins over the label
--   read from Apollo's codes; an import still fills only what is empty (company_import_facts).

create or replace function app.company_merge(p_keep uuid, p_remove uuid, p_at timestamptz) returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_keep app.companies;
    v_remove app.companies;
    v_people uuid[];
    v_projects int;
    v_sign_in int;
    v_since timestamptz;
    v_uid uuid;
    v_plain boolean;
begin
    if v_studio is null or p_keep = p_remove then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    -- The same order as every other taker of these locks: two merges cannot deadlock.
    perform pg_advisory_xact_lock(hashtextextended('company:' || least(p_keep, p_remove)::text, 0));
    perform pg_advisory_xact_lock(hashtextextended('company:' || greatest(p_keep, p_remove)::text, 0));
    perform 1 from app.companies c where c.id in (p_keep, p_remove) order by c.id for update;
    select * into v_keep from app.companies c where c.id = p_keep and c.studio_id = v_studio;
    if not found then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    select * into v_remove from app.companies c where c.id = p_remove and c.studio_id = v_studio;
    if not found then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    -- Who may: an Admin always. The sales lead, and a rep onboarding their prospect into the
    -- client of the same name, only when the one removed is a prospect with no project and no
    -- sign-in person: moving a client's sign-in people shows them another company's work.
    v_plain := v_remove.client_since is null
        and not exists (select 1 from app.projects p where p.client_company_id = p_remove)
        and not exists (select 1 from app.client_users u where u.client_company_id = p_remove);
    if not (app.current_user_has_studio_cap('users.manage')
            or (app.sales_sees_all() and v_plain)
            or (app.sales_has_cap('sales.use') and v_plain
                and v_keep.client_since is not null
                and app.company_visible_to_sales(p_remove)
                and lower(btrim(v_keep.name)) = lower(btrim(v_remove.name)))) then
        raise exception 'company_not_found' using errcode = '42501';
    end if;

    -- Remove's name must not collide when keep becomes a client through it.
    v_since := case when v_keep.client_since is null then v_remove.client_since
                    when v_remove.client_since is null then v_keep.client_since
                    else least(v_keep.client_since, v_remove.client_since) end;
    if v_keep.client_since is null and v_since is not null and exists (
        select 1 from app.companies c
        where c.studio_id = v_studio and c.client_since is not null
          and c.id not in (p_keep, p_remove) and lower(c.name) = lower(v_keep.name)) then
        raise exception 'name_taken' using errcode = '23505';
    end if;

    with moved as (
        update app.sales_people set company_id = p_keep, updated_at = p_at
        where company_id = p_remove returning id)
    select coalesce(array_agg(id), '{}') into v_people from moved;
    update app.sales_import_companies ic set company_id = p_keep
    where ic.company_id = p_remove
      and not exists (select 1 from app.sales_import_companies k
                      where k.company_id = p_keep and k.job_id = ic.job_id);
    delete from app.sales_import_companies where company_id = p_remove;
    -- The same company under one id: a project whose company is fixed (work started) moves
    -- too. app.projects_company_guard stops a person changing it, so this one statement runs
    -- with no person in the context.
    v_uid := app.current_user_id();
    perform set_config('app.user_id', '', true);
    update app.projects set client_company_id = p_keep where client_company_id = p_remove;
    get diagnostics v_projects = row_count;
    perform set_config('app.user_id', coalesce(v_uid::text, ''), true);
    update app.client_users set client_company_id = p_keep where client_company_id = p_remove;
    get diagnostics v_sign_in = row_count;

    -- The sales facts: keep's, empty ones filled from remove's.
    if exists (select 1 from app.company_sales s where s.company_id = p_remove) then
        if exists (select 1 from app.company_sales s where s.company_id = p_keep) then
            update app.company_sales k
            set segment = coalesce(nullif(btrim(k.segment), ''), r.segment),
                sub_segment = coalesce(nullif(btrim(k.sub_segment), ''), r.sub_segment),
                notes = coalesce(nullif(btrim(k.notes), ''), r.notes),
                added_by = coalesce(k.added_by, r.added_by),
                updated_at = p_at
            from app.company_sales r
            where k.company_id = p_keep and r.company_id = p_remove;
        else
            insert into app.company_sales (company_id, studio_id, segment, sub_segment, notes,
                                           twenty_id, added_by, created_at, updated_at)
            select p_keep, studio_id, segment, sub_segment, notes, null, added_by, created_at, p_at
            from app.company_sales where company_id = p_remove;
        end if;
    end if;

    update app.companies k
    set website = coalesce(nullif(btrim(k.website), ''), v_remove.website),
        location = coalesce(nullif(btrim(k.location), ''), v_remove.location),
        country = coalesce(k.country, v_remove.country),
        -- 0105: the facts of 0104, keep's when it has them, else remove's.
        linkedin_url = coalesce(nullif(btrim(k.linkedin_url), ''), v_remove.linkedin_url),
        phone = coalesce(nullif(btrim(k.phone), ''), v_remove.phone),
        founded_year = coalesce(k.founded_year, v_remove.founded_year),
        naics_code = coalesce(k.naics_code, v_remove.naics_code),
        sic_code = coalesce(k.sic_code, v_remove.sic_code),
        client_since = v_since,
        updated_at = p_at
    where k.id = p_keep;

    insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data)
    select v_studio, x.id, p_at, app.current_user_id(), 'change',
           format('Company merged into %s (was %s)', v_keep.name, v_remove.name),
           jsonb_build_object('field', 'company',
                              'from', jsonb_build_object('id', p_remove, 'name', v_remove.name),
                              'to', jsonb_build_object('id', p_keep, 'name', v_keep.name),
                              'merged', true)
    from unnest(v_people) as x(id);

    insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at)
    values (v_studio, app.current_user_id(), 'company.merged', 'company', p_keep,
            jsonb_build_object('removed', p_remove, 'removed_name', v_remove.name,
                               'kept_name', v_keep.name, 'people', cardinality(v_people),
                               'projects', v_projects, 'sign_in_people', v_sign_in),
            p_at);

    -- No Twenty id is lost: remove's (and those merged into it before) stay with keep, as its
    -- own when keep had none, else among the merged ones the copy also matches on.
    update app.company_sales k
    set merged_twenty_ids = k.merged_twenty_ids || r.merged_twenty_ids
        || case when r.twenty_id is not null and k.twenty_id is not null
                then array[r.twenty_id] else '{}'::text[] end
    from app.company_sales r
    where k.company_id = p_keep and r.company_id = p_remove;
    if (select twenty_id from app.company_sales where company_id = p_keep) is null then
        with r as (
            update app.company_sales set twenty_id = null
            where company_id = p_remove and twenty_id is not null returning twenty_id)
        update app.company_sales k set twenty_id = r.twenty_id from r where k.company_id = p_keep;
    end if;
    delete from app.companies where id = p_remove;
    return cardinality(v_people);
end
$$;

-- A person's own LinkedIn, switchboard and founded year (empty clears). The NAICS and SIC codes
-- stay as an import left them: a person sets the industry in words (the segment).
create function app.company_facts_set(
    p_id uuid, p_linkedin_url text, p_phone text, p_founded_year integer, p_at timestamptz
) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
begin
    perform app.company_require(p_id, 'details');
    if p_founded_year is not null and p_founded_year not between 1600 and 2100 then
        raise exception 'invalid_founded_year' using errcode = '22023';
    end if;
    update app.companies
    set linkedin_url = nullif(btrim(p_linkedin_url), ''), phone = nullif(btrim(p_phone), ''),
        founded_year = p_founded_year::smallint, updated_at = p_at
    where id = p_id;
end
$$;
revoke all on function app.company_facts_set(uuid, text, text, integer, timestamptz) from public;
grant execute on function app.company_facts_set(uuid, text, text, integer, timestamptz) to xp_app;
