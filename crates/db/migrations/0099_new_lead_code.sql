-- 16 Dec 2026 (UX review 2.4). The shown code of the built-in "New lead" status becomes NEW (it was
-- UNKNOWN, which read like an error right after an import). The key stays UNKNOWN: everything stored
-- names the key. Expand-only; the previous version shows the old code and keeps working.

-- Only where it is still the default, and only if the studio has no status already shown as NEW
-- (shown codes are unique per studio).
update app.sales_statuses s
set short_code = 'NEW'
where s.code = 'UNKNOWN'
  and s.short_code = 'UNKNOWN'
  and not exists (
      select 1 from app.sales_statuses o
      where o.studio_id = s.studio_id and o.short_code = 'NEW');

-- The seed of a new studio (0091's, with NEW as the shown code of UNKNOWN; nothing else changes).
create or replace function app.sales_seed_studio(p_studio uuid) returns void
language sql volatile
set search_path = app, pg_temp
as $$
    insert into app.sales_statuses
        (studio_id, code, short_code, label, lane, colour, needs_follow_up, position,
         quick_button, builtin)
    select p_studio, v.code, v.short_code, v.label, v.lane, v.colour, v.fu, v.pos, v.quick, true
    from (values
        ('UNKNOWN',       'NEW',        'New lead',                'working', 'gray',      false,  0, false),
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
