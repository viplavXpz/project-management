-- Moves the demo's whole past and future in time (run as the superuser on the demo database only).
--
--   select demo.shift('2026-12-02', '2026-12-04');   -- what was "today" becomes another day
--   ... since => t0, till => t1, delta => '-3 hours'  -- what lies in [t0, t1) moves by delta instead (till null: no end)
--
-- Days move by working days (Monday to Friday), so a date three working days away stays three
-- working days away and never lands on a weekend. It rewrites every date, timestamp, JSON value and
-- text with a day in it ("Tue 2 Dec", "2026-12-02"). Sessions stay: the story's people are signed in meanwhile. Triggers are off.
create schema if not exists demo;

-- d seen from `g` (the old today), put at the same working-day distance from `t` (the new today)
create or replace function demo.day(d date, g date, t date) returns date language plpgsql immutable as $$
declare k int := 0; x date := t;
begin
  if d is null or d = g then return case when d is null then null else t end; end if;
  if abs(d - g) > 3000 then return d; end if;
  if d > g then
    select count(*) into k from generate_series(g + 1, d, interval '1 day') s where extract(isodow from s) < 6;
    while k > 0 loop x := x + 1; if extract(isodow from x) < 6 then k := k - 1; end if; end loop;
  else
    select count(*) into k from generate_series(d, g - 1, interval '1 day') s where extract(isodow from s) < 6;
    while k > 0 loop x := x - 1; if extract(isodow from x) < 6 then k := k - 1; end if; end loop;
  end if;
  return x;
end $$;

create or replace function demo.ts(v timestamptz, g date, t date, since timestamptz, till timestamptz, delta interval) returns timestamptz language plpgsql stable as $$
declare l timestamp;
begin
  if v is null or v = 'infinity' or v = '-infinity' then return v; end if;
  if since is not null and v >= since and (till is null or v < till) then return v + delta; end if;
  if g = t then return v; end if;
  l := v at time zone 'Asia/Kolkata';
  return (demo.day(l::date, g, t) + l::time) at time zone 'Asia/Kolkata';
end $$;

-- Every day inside a text, longest form first.
create or replace function demo.txt(v text, g date, t date, since timestamptz, till timestamptz, delta interval) returns text language plpgsql stable as $$
declare
  re constant text := '\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?(?:Z|[+-]\d\d:\d\d)|\y\d{4}-\d\d-\d\d\y|(?:\y(?:Mon|Tue|Wed|Thu|Fri|Sat|Sun) )?\y\d{1,2}(?:–\d{1,2})? (?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)\y(?: \d{4})?';
  rest text := v; out text := ''; m text; p int; n text; d date; d2 date; a text[];
begin
  if v is null or v !~ re then return v; end if;
  loop
    m := substring(rest from '(' || re || ')');
    exit when m is null;
    p := strpos(rest, m);
    if m ~ 'T\d\d:' then
      n := to_char(demo.ts(m::timestamptz, g, t, since, till, delta) at time zone 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"');
    elsif m ~ '^\d{4}-' then n := demo.day(m::date, g, t)::text;
    else
      a := regexp_match(m, '^(?:([A-Z][a-z]{2}) )?(\d{1,2})(?:–(\d{1,2}))? ([A-Z][a-z]{2})(?: (\d{4}))?$');
      begin
        d := to_date(coalesce(a[3], a[2]) || ' ' || a[4] || ' ' || coalesce(a[5], extract(year from g)::text), 'DD Mon YYYY');
        -- no year given: the one nearest to the old today
        if a[5] is null and d - g > 183 then d := (d - interval '1 year')::date; elsif a[5] is null and g - d > 183 then d := (d + interval '1 year')::date; end if;
        d2 := demo.day(d, g, t);
        if a[3] is not null then
          d := demo.day((date_trunc('month', d) + make_interval(days => a[2]::int - 1))::date, g, t);
          n := to_char(d, case when date_trunc('month', d) = date_trunc('month', d2) then 'FMDD' else 'FMDD Mon' end) || '–' || to_char(d2, 'FMDD Mon');
        else n := case when a[1] is not null then to_char(d2, 'Dy ') else '' end || to_char(d2, 'FMDD Mon') || case when a[5] is not null then to_char(d2, ' YYYY') else '' end; end if;
      exception when others then n := m; end;
    end if;
    out := out || left(rest, p - 1) || n; rest := substr(rest, p + length(m));
  end loop;
  return out || rest;
end $$;

create or replace function demo.shift(g date, t date, since timestamptz default null, till timestamptz default null, delta interval default '0') returns void language plpgsql as $$
declare r record; has text := '\d{4}-\d\d-\d\d|\d (Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)\y';
begin
  if g = t and (since is null or delta = interval '0') then return; end if;
  perform set_config('session_replication_role', 'replica', true);
  for r in
    select c.oid::regclass as tab,
      string_agg(case
        when a.atttypid = 'date'::regtype then format('%I = demo.day(%1$I, $1, $2)', a.attname)
        when a.atttypid = 'timestamptz'::regtype then format('%I = demo.ts(%1$I, $1, $2, $3, $4, $5)', a.attname)
        when a.atttypid = 'jsonb'::regtype then format('%I = case when %1$I::text ~ $6 then demo.txt(%1$I::text, $1, $2, $3, $4, $5)::jsonb else %1$I end', a.attname)
        else format('%I = case when %1$I ~ $6 then demo.txt(%1$I, $1, $2, $3, $4, $5) else %1$I end', a.attname) end, ', ') as sets
    from pg_class c join pg_namespace ns on ns.oid = c.relnamespace join pg_attribute a on a.attrelid = c.oid
    where ns.nspname in ('app', 'demo') and c.relkind in ('r', 'p') and not c.relispartition and c.relname <> 'sessions' and a.attnum > 0 and not a.attisdropped and a.attgenerated = ''
      and a.atttypid in ('date'::regtype, 'timestamptz'::regtype, 'jsonb'::regtype, 'text'::regtype)
    group by c.oid order by c.oid
  loop
    execute format('update %s set %s', r.tab, r.sets) using g, t, since, till, delta, has;
  end loop;
end $$;
