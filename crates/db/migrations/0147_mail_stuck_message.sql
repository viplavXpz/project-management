-- Round 4 of the 23 Dec audit, area 6 (item 6.2): the message a rep's mailbox check keeps
-- stopping at.
--
-- A message Gmail keeps refusing (a repeated 5xx, or a 403 that is not a rate limit) stopped the
-- check at the same place every 3 minutes, so none of the rep's later mail was read again, for
-- good. From this release the check remembers the message it stopped at and how many checks in
-- a row stopped there; at the fifth (15 minutes) it is skipped as unreadable (its "Could not be
-- read: open Gmail" trace for a lead's reply, and the Admin alert), and the check reads on. Both
-- are reset once a message is read.
--
-- Expand-only: two columns, one nullable and one with a constant default (no table rewrite),
-- nothing dropped or renamed. The release before selects its columns by name and never reads
-- these. Locks are waited for at most 3 s, so a slow reader cannot stall the site behind this.

set local lock_timeout = '3s';

alter table app.sales_google_connections
    add column if not exists stuck_message_id text null,
    add column if not exists stuck_count int not null default 0;

comment on column app.sales_google_connections.stuck_message_id is
    'The Gmail message the last mailbox check stopped at (round 4, 6.2). Null: the last check read on.';
comment on column app.sales_google_connections.stuck_count is
    'How many checks in a row stopped at stuck_message_id; at 5 it is skipped as unreadable.';
