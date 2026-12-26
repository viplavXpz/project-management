-- Round 4 of the 23 Dec audit, area 6 (item 6.2): the message a rep's mailbox check keeps
-- stopping at.
--
-- A message Gmail keeps refusing (a repeated 5xx, or a 403 that is not a rate limit) stopped the
-- check at the same place every 3 minutes, so none of the rep's later mail was read again, for
-- good. From this release the check remembers the message it stopped at, how many checks in a
-- row stopped there, and when the first of them did. Once at least 5 checks and at least 2 hours
-- have stopped there (round 5, 3.1: a short Gmail outage must not skip a lead's reply), it is
-- skipped as unreadable (its "Could not be read: open Gmail" trace for a lead's reply, and the
-- Admin alert), and the check reads on. All three are reset once that message is read or
-- skipped, or a check finishes without meeting it.
--
-- Expand-only: three columns, two nullable and one with a constant default (no table rewrite),
-- nothing dropped or renamed. The release before selects its columns by name and never reads
-- these. Locks are waited for at most 3 s, so a slow reader cannot stall the site behind this.
-- Re-runnable: every column is added only if missing.

set local lock_timeout = '3s';

alter table app.sales_google_connections
    add column if not exists stuck_message_id text null,
    add column if not exists stuck_count int not null default 0,
    add column if not exists stuck_since timestamptz null;

comment on column app.sales_google_connections.stuck_message_id is
    'The Gmail message the last mailbox check stopped at (round 4, 6.2). Null: the last check read on.';
comment on column app.sales_google_connections.stuck_count is
    'How many checks in a row stopped at stuck_message_id; skipped as unreadable at 5 once stuck_since is 2 hours old.';
comment on column app.sales_google_connections.stuck_since is
    'When the first check stopped at stuck_message_id (round 5, 3.1). Null: not stuck.';
