-- Round 5 of the 23 Dec audit, area 5 (item 5.4): a lead whose only address in Apollo is the
-- one that bounced.
--
-- "Find numbers and emails" asks Apollo again for a lead whose email bounced (round 4, 9.7).
-- When Apollo has only that same bounced address, the answer was refused (never the same address
-- again) and nothing was remembered, so every later press asked, and paid, for it again. From
-- this release the lead remembers it: `apollo_bounced_only` holds the MD5 of the email key
-- (`app.sales_email_key`) of the address Apollo gave back. While the lead's email still has that
-- key, the lead is left out of "needs an email" (and the cost line); once the email changes,
-- the mark no longer matches and Apollo may be asked again. Only a digest is kept, never a
-- second copy of the address.
--
-- Expand-only: one nullable column (no table rewrite) and one new function, nothing dropped or
-- renamed. The release before selects its columns by name and never reads it. Locks are waited
-- for at most 3 s, so a slow reader cannot stall the site behind this.

set local lock_timeout = '3s';

alter table app.sales_people
    add column if not exists apollo_bounced_only text null;

comment on column app.sales_people.apollo_bounced_only is
    'MD5 of app.sales_email_key of the bounced address Apollo gave back as the only one it has '
    '(round 5, 5.4). While it matches the email, Find numbers and emails does not ask for one.';

-- The lead's email is the bounced address Apollo said it only has (the mark above matches it).
create function app.sales_apollo_bounced_only(p_email public.citext, p_mark text) returns boolean
language sql immutable parallel safe
as $$
    select p_mark is not null and p_mark = md5(app.sales_email_key(p_email::text))
$$;

grant execute on function app.sales_apollo_bounced_only(public.citext, text) to xp_app;
