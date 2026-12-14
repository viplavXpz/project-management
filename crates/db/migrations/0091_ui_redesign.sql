-- UI redesign (11 Dec 2026). Expand-only: the previous version runs on this unchanged.
--
-- 1. Find (`GET /api/find`): trigram indexes for the project and client searches. The sales
--    people and companies already have theirs (0052, 0056).
-- 2. The first status's default name becomes "New lead" where a studio never renamed it. The
--    key stays UNKNOWN (everything stored names the key, never the label).

create index projects_name_trgm on app.projects
    using gin (lower(name) public.gin_trgm_ops);
create index projects_code_trgm on app.projects
    using gin (lower(code) public.gin_trgm_ops);
create index client_companies_name_trgm on app.client_companies
    using gin (lower(name) public.gin_trgm_ops);

-- Only where it is still the seeded "Unknown", and not where the studio already calls another
-- status "New lead" (labels are not unique: two of that name would read the same).
update app.sales_statuses s
set label = 'New lead'
where s.code = 'UNKNOWN'
  and s.label = 'Unknown'
  and not exists (
      select 1 from app.sales_statuses o
      where o.studio_id = s.studio_id
        and o.code <> s.code
        and lower(btrim(o.label)) = 'new lead');

-- The seed of a new studio (0090's, with "New lead" for UNKNOWN; nothing else changes).
create or replace function app.sales_seed_studio(p_studio uuid) returns void
language sql volatile
set search_path = app, pg_temp
as $$
    insert into app.sales_statuses
        (studio_id, code, short_code, label, lane, colour, needs_follow_up, position,
         quick_button, builtin)
    select p_studio, v.code, v.short_code, v.label, v.lane, v.colour, v.fu, v.pos, v.quick, true
    from (values
        ('UNKNOWN',       'UNKNOWN',    'New lead',                'working', 'gray',      false,  0, false),
        ('NC',            'NC',         'Not contactable',         'working', 'blue',      false,  1, false),
        ('CB',            'CB',         'Call back',               'working', 'yellow',    true,   2, true),
        ('FU',            'FU',         'Fresh unqualified lead',  'working', 'orange',    true,   3, false),
        ('FP',            'FP',         'Future prospect',         'working', 'turquoise', true,   4, true),
        ('FOK',           'FOK',        'Find other KDM',          'working', 'green',     false,  5, true),
        ('MB',            'MB',         'Mail brochure',           'working', 'green',     true,   6, false),
        ('DC',            'DC',         'Discovery call done',     'working', 'red',       false,  7, true),
        ('NR',            'NR',         'No response',             'working', 'gray',      false,  8, false),
        ('MS',            'MS',         'Meeting scheduled',       'meeting', 'pink',      false,  9, true),
        ('CO',            'CO',         'Company onboarded',       'closed',  'purple',    false, 10, false),
        ('NI',            'NI',         'Not interested',          'closed',  'red',       false, 11, true),
        ('NNF',           'NNF',        'No number found',         'closed',  'gray',      false, 12, false),
        ('NS',            'NS',         'NS',                      'closed',  'gray',      false, 13, false),
        ('IN',            'IN',         'International number',    'closed',  'purple',    false, 14, false),
        ('IRRELEVANT',    'IRRELEVANT', 'Irrelevant',              'closed',  'gray',      false, 15, false),
        ('LO',            'LO',         'Left org',                'closed',  'red',       false, 16, false),
        ('UNFIT',         'UNFIT',      'Unfit',                   'closed',  'red',       false, 17, false),
        ('RE',            'RE',         'Repetitive entry',        'closed',  'orange',    false, 18, false),
        ('DC_IRRELEVANT', 'DC_IRREL',   'DC irrelevant',           'closed',  'gray',      false, 19, false),
        ('COLD',          'COLD',       'Cold',                    'closed',  'sky',       false, 20, false)
    ) as v (code, short_code, label, lane, colour, fu, pos, quick)
    on conflict (studio_id, code) do nothing
$$;
revoke all on function app.sales_seed_studio(uuid) from public;
grant execute on function app.sales_seed_studio(uuid) to xp_app;
