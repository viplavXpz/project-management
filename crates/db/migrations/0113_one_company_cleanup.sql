-- One company record, the clean-up (CONTRACT migration: release it with
-- `deploy/release.sh <tag> --contract`; see docs/operations/deploy.md, "The one-company clean-up").
--
-- 0097 moved app.client_companies and app.sales_companies into app.companies and
-- app.company_sales and kept both old tables for one release: client_companies mirrored a new row
-- into app.companies (the previous release's New project during the deploy) and sales_companies
-- refused writes (company_moved). That release (df97f8d, 17 Dec 2026) reads neither table, so they
-- go now.
--
-- The owner's condition (17 Dec): no data loss. So before anything is dropped this migration
-- checks every row of both old tables against the new tables, column by column as 0097 carried
-- it, and that nothing points at an old table any more. A deliberate change made since the move
-- is not a loss, and passes when the new record shows it:
-- * a value that differs passes only when the record (app.companies, or app.company_sales for the
--   sales part) was changed after the move: its updated_at is later than both the move (when 0097
--   was applied) and the value the move gave it. Every write function sets updated_at (rename,
--   details, facts, sales part, import fill and facts, mark client, merge on the kept record, the
--   copy from Twenty);
-- * an old id missing from app.companies passes only when a company.merged audit event after the
--   move removed it, into a company that is still there (following later merges of that one).
-- Anything else stops the migration with an error naming the row, and the whole migration (one
-- transaction) is undone: nothing is dropped. The same checks, read-only, are in the deploy note
-- so they can be run on the server before the release.
--
-- Every drop is RESTRICT: anything else that still depends on an old table stops it as well.

do $$
declare
    v_id     uuid;
    v_other  uuid;
    v_what   text;
    -- When 0097 ran; without sqlx's record, nothing counts as changed since (strict).
    v_moved  timestamptz := 'infinity';
    -- Old ids a recorded merge removed into a company that is still there.
    v_merged uuid[];
begin
    -- 0. Forced row-level security applies to the owner too: the checks below only mean something
    -- when this role reads every row of every table they look at.
    select string_agg(t::text, ', ' order by t::text) into v_what
    from unnest(array['app.client_companies', 'app.sales_companies', 'app.companies',
                      'app.company_sales', 'app.projects', 'app.client_users', 'app.sales_people',
                      'app.sales_import_companies', 'app.audit_events']::regclass[]) t
    where row_security_active(t)
      and not exists (select 1 from pg_policy p
                      where p.polrelid = t and p.polpermissive and p.polcmd in ('*', 'r')
                        and (0::oid = any(p.polroles)
                             or (select oid from pg_roles where rolname = current_user) = any(p.polroles))
                        and pg_get_expr(p.polqual, p.polrelid) = 'true');
    if v_what is not null then
        raise exception 'company_cleanup: % cannot read every row of %; nothing was dropped',
            current_user, v_what;
    end if;

    if to_regclass('_sqlx_migrations') is not null then
        execute 'select installed_on from _sqlx_migrations where version = 97 and success'
        into v_moved;
        v_moved := coalesce(v_moved, 'infinity');
    end if;

    with recursive merges as (
        select (a.data ->> 'removed')::uuid as removed, a.target_id as kept
        from app.audit_events a
        where a.action = 'company.merged' and a.target_type = 'company' and a.at > v_moved
          and a.data ? 'removed' and a.target_id is not null
    ), chain (removed, kept, depth) as (
        select removed, kept, 1 from merges
        union all
        select c.removed, m.kept, c.depth + 1
        from chain c join merges m on m.removed = c.kept
        where c.depth < 100
    )
    select coalesce(array_agg(distinct c.removed), '{}') into v_merged
    from chain c
    where exists (select 1 from app.companies k where k.id = c.kept)
      and not exists (select 1 from app.companies r where r.id = c.removed);

    -- 1. Every client, with its id: name, client since and made at its creation (0097 section 4,
    -- and the mirror trigger for clients made during the deploy).
    select cc.id,
           case when c.id is null then 'is not in app.companies, and no recorded merge removed it'
                else 'differs in app.companies (' || concat_ws(', ',
                    case when c.studio_id is distinct from cc.studio_id then 'studio_id' end,
                    case when c.name is distinct from cc.name then 'name' end,
                    case when c.client_since is distinct from cc.created_at then 'client_since' end,
                    case when c.created_at is distinct from cc.created_at then 'created_at' end)
                    || '), and the record has not changed since the move'
           end
    into v_id, v_what
    from app.client_companies cc
    left join app.companies c on c.id = cc.id
    where (c.id is null and cc.id <> all (v_merged))
       or (c.id is not null
           and (c.studio_id, c.name, c.client_since, c.created_at)
               is distinct from (cc.studio_id, cc.name, cc.created_at, cc.created_at)
           and not (c.updated_at > v_moved and c.updated_at > cc.created_at))
    order by cc.id
    limit 1;
    if found then
        raise exception 'company_cleanup: app.client_companies row % %; nothing was dropped',
            v_id, v_what;
    end if;

    -- 2. Every sales company with no link: a company with its own id and details.
    select sc.id,
           case when c.id is null then 'is not in app.companies, and no recorded merge removed it'
                else 'differs in app.companies (' || concat_ws(', ',
                    case when c.studio_id is distinct from sc.studio_id then 'studio_id' end,
                    case when c.name is distinct from sc.name then 'name' end,
                    case when c.website is distinct from sc.website then 'website' end,
                    case when c.location is distinct from sc.location then 'location' end,
                    case when c.country is distinct from sc.country then 'country' end,
                    case when c.created_at is distinct from sc.created_at then 'created_at' end,
                    case when c.updated_at is distinct from sc.updated_at then 'updated_at' end)
                    || '), and the record has not changed since the move'
           end
    into v_id, v_what
    from app.sales_companies sc
    left join app.companies c on c.id = sc.id
    where sc.client_company_id is null
      and ((c.id is null and sc.id <> all (v_merged))
           or (c.id is not null
               and (c.studio_id, c.name, c.website, c.location, c.country, c.created_at,
                    c.updated_at)
                   is distinct from
                   (sc.studio_id, sc.name, sc.website, sc.location, sc.country, sc.created_at,
                    sc.updated_at)
               and not (c.updated_at > v_moved and c.updated_at > sc.updated_at)))
    order by sc.id
    limit 1;
    if found then
        raise exception 'company_cleanup: app.sales_companies row % %; nothing was dropped',
            v_id, v_what;
    end if;

    -- 3. Every linked sales company: the client's record holds its details (a client had none of
    -- its own before 0097, so they are the sales company's as they were).
    select sc.id, sc.client_company_id,
           case when c.id is null then 'is not in app.companies, and no recorded merge removed it'
                else 'differs in app.companies (' || concat_ws(', ',
                    case when c.studio_id is distinct from sc.studio_id then 'studio_id' end,
                    case when c.website is distinct from sc.website then 'website' end,
                    case when c.location is distinct from sc.location then 'location' end,
                    case when c.country is distinct from sc.country then 'country' end)
                    || '), and the record has not changed since the move'
           end
    into v_id, v_other, v_what
    from app.sales_companies sc
    left join app.companies c on c.id = sc.client_company_id
    where sc.client_company_id is not null
      and ((c.id is null and sc.client_company_id <> all (v_merged))
           or (c.id is not null
               and (c.studio_id, c.website, c.location, c.country)
                   is distinct from (sc.studio_id, sc.website, sc.location, sc.country)
               and not (c.updated_at > v_moved and c.updated_at > sc.updated_at)))
    order by sc.id
    limit 1;
    if found then
        raise exception 'company_cleanup: app.sales_companies row % (linked to client %): the client %; nothing was dropped',
            v_id, v_other, v_what;
    end if;

    -- 4. The sales part of every sales company, on the record it became (gone with it when a
    -- recorded merge removed that record: the merge carried it to the kept one).
    select sc.id, coalesce(sc.client_company_id, sc.id),
           case when s.company_id is null then 'has no sales part in app.company_sales'
                else 'differs in app.company_sales (' || concat_ws(', ',
                    case when s.studio_id is distinct from sc.studio_id then 'studio_id' end,
                    case when s.segment is distinct from sc.segment then 'segment' end,
                    case when s.sub_segment is distinct from sc.sub_segment then 'sub_segment' end,
                    case when s.notes is distinct from sc.notes then 'notes' end,
                    case when s.twenty_id is distinct from sc.twenty_id then 'twenty_id' end,
                    case when s.added_by is distinct from sc.owner_id then 'added_by (the owner)' end,
                    case when s.created_at is distinct from sc.created_at then 'created_at' end)
                    || '), and the sales part has not changed since the move'
           end
    into v_id, v_other, v_what
    from app.sales_companies sc
    left join app.company_sales s on s.company_id = coalesce(sc.client_company_id, sc.id)
    where (s.company_id is null and coalesce(sc.client_company_id, sc.id) <> all (v_merged))
       or (s.company_id is not null
           and (s.studio_id, s.segment, s.sub_segment, s.notes, s.twenty_id, s.added_by,
                s.created_at)
               is distinct from
               (sc.studio_id, sc.segment, sc.sub_segment, sc.notes, sc.twenty_id, sc.owner_id,
                sc.created_at)
           and not (s.updated_at > v_moved and s.updated_at > sc.updated_at))
    order by sc.id
    limit 1;
    if found then
        raise exception 'company_cleanup: app.sales_companies row % (company %) %; nothing was dropped',
            v_id, v_other, v_what;
    end if;

    -- 5. Nothing points at an old id: projects, sign-in people, sales people and import marks
    -- all name a company of the one record, in their own studio.
    select r.tbl, r.id, r.company_id into v_what, v_id, v_other
    from (select 'app.projects' as tbl, p.id, p.client_company_id as company_id, p.studio_id
          from app.projects p
          union all
          select 'app.client_users', u.user_id, u.client_company_id, u.studio_id
          from app.client_users u
          union all
          select 'app.sales_people', sp.id, sp.company_id, sp.studio_id
          from app.sales_people sp
          union all
          select 'app.sales_import_companies', ic.job_id, ic.company_id, ic.studio_id
          from app.sales_import_companies ic) r
    where r.company_id is not null
      and not exists (select 1 from app.companies c
                      where c.id = r.company_id and c.studio_id = r.studio_id)
    order by r.tbl, r.id
    limit 1;
    if found then
        raise exception 'company_cleanup: % row % points at company %, which is not in app.companies; nothing was dropped',
            v_what, v_id, v_other;
    end if;

    -- 6. No foreign key outside the old tables still references one of them.
    select format('%I on %s still references %s', c.conname, c.conrelid::regclass,
                  c.confrelid::regclass)
    into v_what
    from pg_constraint c
    where c.contype = 'f'
      and c.confrelid in ('app.client_companies'::regclass, 'app.sales_companies'::regclass)
      and c.conrelid not in ('app.client_companies'::regclass, 'app.sales_companies'::regclass)
    order by c.conrelid::regclass::text, c.conname
    limit 1;
    if found then
        raise exception 'company_cleanup: the foreign key %; nothing was dropped', v_what;
    end if;
end
$$;

-- The deploy window is over: the mirror and the refusal go, then the tables (sales_companies
-- first: it references client_companies). Their policies, indexes and grants go with them.
drop trigger sales_companies_moved on app.sales_companies;
drop function app.sales_companies_moved();
drop trigger client_companies_mirror on app.client_companies;
drop function app.client_companies_mirror();
drop table app.sales_companies;
drop table app.client_companies;
