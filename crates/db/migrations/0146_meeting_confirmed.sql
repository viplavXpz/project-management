-- Round 3 of the 23 Dec audit, area 5 (item 5.2): when Google confirmed a meeting's booking.
-- Expand-only: one nullable column, no default, nothing dropped or renamed. The release before
-- never reads or writes it (it selects its columns by name), so it keeps working on it. Locks are
-- waited for at most 5 s, so a slow reader cannot stall the site behind this migration.
--
-- A booking is reserved (the row, with our own event id) before Google is asked (round 2, 5.9).
-- When Google's answer never comes the row stays `booked` with no Meet link, and every other
-- reader took it for a meeting: the client got reminders, Move claimed an invitation went, and a
-- reminder's history entry made Book again refuse it. From this release on the booking sets
-- `confirmed_at` once Google answered and the meeting was saved; reminders, the lead's "booked
-- meeting", the meet link in emails and Move read only confirmed meetings.
--
-- Backfill: a meeting made before this release is confirmed when it has a Meet link (only a
-- confirmed booking saves one) or its "Meeting booked" entry on the lead's history (written in
-- the same transaction as the confirmation), at that entry's time, else when it was created.
-- A reservation with neither is left unconfirmed: Google never confirmed it. Idempotent.

set local lock_timeout = '5s';

alter table app.sales_meetings add column if not exists confirmed_at timestamptz null;

comment on column app.sales_meetings.confirmed_at is
    'When Google confirmed the booking and it was saved (round 3, 5.2). Null: a reservation whose answer from Google never came; not a meeting to remind, move or show as booked.';

update app.sales_meetings m
   set confirmed_at = coalesce(
           (select min(t.at) from app.sales_timeline t
             where t.ref_id = m.id and t.kind = 'meeting'
               and t.summary like 'Meeting booked%'),
           m.created_at)
 where m.confirmed_at is null
   and (m.meet_url is not null
        or exists (select 1 from app.sales_timeline t
                    where t.ref_id = m.id and t.kind = 'meeting'
                      and t.summary like 'Meeting booked%'));
