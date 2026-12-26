-- Round 4 of the 23 Dec audit, area 6 (item 6.2): the message a rep's mailbox check keeps
-- stopping at.
--
-- A message Gmail keeps refusing (a repeated 5xx, or a 403 that is not a rate limit) stopped the
-- check at the same place every 3 minutes, so none of the rep's later mail was read again, for
-- good. From this release the check remembers the message it stopped at, how many checks in a
-- row stopped there, and when the first of them did. After 5 checks (about 15 minutes) the check
-- reads on past it (round 6, 3.1: one message no longer holds back the rep's later mail) and asks
-- for it by id at the start of each check. Once it is 2 hours old it is skipped as unreadable
-- when its headers can be read or are refused for good (its "Could not be read: open Gmail"
-- trace for a lead's reply, and the Admin alert); past 24 hours it is skipped even when they
-- cannot (round 5, 3.1: a short Gmail outage must not skip a lead's reply). All three are reset
-- once that message is read or skipped, or a check finishes without meeting it before it was
-- read past.
--
-- Round 6, 3.3: an index on the Gmail message id. The check asks, once per check, which of up to
-- a few thousand listed ids are already kept; with no index that was a scan of the rep's threads
-- for each id, every 3 minutes, growing with every email the team sends.
--
-- Expand-only: three columns, two nullable and one with a constant default (no table rewrite),
-- and one index; nothing dropped or renamed. The release before selects its columns by name and
-- never reads these. The index is built in the migration's transaction (`sales_email_messages`
-- is small: a few thousand rows), blocking writes to it for a moment. Locks are waited for at
-- most 3 s, so a slow reader cannot stall the site behind this. Re-runnable: every column and the
-- index are added only if missing.

set local lock_timeout = '3s';

alter table app.sales_google_connections
    add column if not exists stuck_message_id text null,
    add column if not exists stuck_count int not null default 0,
    add column if not exists stuck_since timestamptz null;

comment on column app.sales_google_connections.stuck_message_id is
    'The Gmail message the mailbox check stopped at (round 4, 6.2), or read past and asks for by id (round 6, 3.1). Null: none.';
comment on column app.sales_google_connections.stuck_count is
    'How many checks in a row stopped at or asked again for stuck_message_id; read past at 5, skipped as unreadable once stuck_since is 2 hours old.';
comment on column app.sales_google_connections.stuck_since is
    'When the first check stopped at stuck_message_id (round 5, 3.1); skipped even unread past 24 hours (round 6, 3.1). Null: not stuck.';

create index if not exists sales_email_messages_gmail_idx
    on app.sales_email_messages (gmail_message_id);
