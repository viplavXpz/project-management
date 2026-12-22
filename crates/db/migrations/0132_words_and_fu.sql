-- Owner's words and status decisions, 22 Dec 2026 (CONTEXT.md). Expand-only: the previous release
-- keeps working on this.
--
-- 1. The built-in "Sales lead" role is shown as "Sales manager" (the key stays sales_lead).
-- 2. FU is "Fresh Unqualified Lead" and needs no date.
-- 3. A new lead starts at FU. The UNKNOWN status row stays, as leads may hold it until the data
--    step; it is hidden where no lead does.

-- Only where the name is still the default, and no other studio role already has the new one
-- (role names are unique per studio and side).
update app.roles r set name = 'Sales manager'
where r.builtin_key = 'sales_lead' and r.name = 'Sales lead'
  and not exists (select 1 from app.roles o
                  where o.studio_id = r.studio_id and o.side = r.side and o.name = 'Sales manager');

-- Only where the label is still the built-in one: a studio that renamed FU keeps its own.
update app.sales_statuses set label = 'Fresh Unqualified Lead'
where code = 'FU' and label = 'Fresh unqualified lead';

-- FU needs no date, whatever the studio calls it.
update app.sales_statuses set needs_follow_up = false where code = 'FU';

-- Gone from the pickers and the daily report where no lead holds it.
update app.sales_statuses s set hidden = true
where s.code = 'UNKNOWN'
  and not exists (select 1 from app.sales_people p
                  where p.studio_id = s.studio_id and p.status = 'UNKNOWN');

alter table app.sales_people alter column status set default 'FU';

-- The seed of a new studio (0099's, with the new FU and UNKNOWN hidden; nothing else changes).
create or replace function app.sales_seed_studio(p_studio uuid) returns void
language sql volatile
set search_path = app, pg_temp
as $$
    insert into app.sales_statuses
        (studio_id, code, short_code, label, lane, colour, needs_follow_up, position,
         quick_button, builtin, hidden)
    select p_studio, v.code, v.short_code, v.label, v.lane, v.colour, v.fu, v.pos, v.quick, true,
           v.code = 'UNKNOWN'
    from (values
        ('UNKNOWN',       'NEW',        'New lead',                'working', 'gray',      false,  0, false),
        ('NC',            'NC',         'Not contactable',         'working', 'blue',      false,  1, false),
        ('CB',            'CB',         'Call back',               'working', 'yellow',    true,   2, true),
        ('FU',            'FU',         'Fresh Unqualified Lead',  'working', 'orange',    false,  3, false),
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
