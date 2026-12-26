-- Round 5 of the 23 Dec audit, area 5 (item 5.4), widened in round 6 (item 5.7): a lead whose
-- email Apollo answered with an address the portal refused.
--
-- "Find numbers and emails" asks Apollo for a lead with no email, or one whose email bounced
-- (round 4, 9.7). Apollo's answer is refused when it is the address that bounced (spelt the same
-- or not: the email key, `app.sales_email_key`, decides), or when another lead already has it
-- (two leads with one email would make every later import of it a doubt). Nothing was
-- remembered, so every later press asked, and paid, for the same refused answer again. From this
-- release the lead remembers it: `apollo_refused_email` holds two MD5 digests, `<lead>:<answer>`:
--   - <lead>: the email key of the lead's own email when the answer came ('' for none);
--   - <answer>: the email key of the address Apollo gave back.
-- While the lead's email still has the same key, the lead is left out of "needs an email" (and
-- the cost line); once its email changes, the mark no longer matches and Apollo may be asked
-- again. Only digests are kept, never a second copy of either address.
--
-- Expand-only: one nullable column (no table rewrite) and one function, nothing dropped or
-- renamed. The release before selects its columns by name and never reads it. Locks are waited
-- for at most 3 s, so a slow reader cannot stall the site behind this. Safe to run again: the
-- column is added only when missing and the function is replaced.

set local lock_timeout = '3s';

alter table app.sales_people
    add column if not exists apollo_refused_email text null;

comment on column app.sales_people.apollo_refused_email is
    'MD5 of app.sales_email_key of the lead''s email, '':'', MD5 of app.sales_email_key of the '
    'address Apollo gave back and the portal refused (the bounced one again, or another lead''s; '
    'round 6, 5.7). While the first part matches the email, Find numbers and emails does not ask.';

-- The digest of an email's key, '' standing for no email (or one with no key).
create or replace function app.sales_email_digest(p_email text) returns text
language sql immutable parallel safe
as $$
    select md5(coalesce(app.sales_email_key(p_email), ''))
$$;

-- Apollo's answer for this lead was refused while it had this email (the mark above matches it).
create or replace function app.sales_apollo_refused(p_email public.citext, p_mark text)
returns boolean
language sql immutable parallel safe
as $$
    select p_mark is not null
       and split_part(p_mark, ':', 1) = app.sales_email_digest(p_email::text)
$$;

grant execute on function app.sales_email_digest(text) to xp_app;
grant execute on function app.sales_apollo_refused(public.citext, text) to xp_app;
