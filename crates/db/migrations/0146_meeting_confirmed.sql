-- Round 3 of the 23 Dec audit, area 5 (item 5.2): when Google confirmed a meeting's booking.
-- Expand-only: two nullable columns, no default, nothing dropped or renamed. The release before
-- never reads or writes them (it selects its columns by name), so it keeps working on them. Locks
-- are waited for at most 3 s (as the runbook and `migrate` say), so a slow reader cannot stall the
-- site behind this migration. Safe to run again.
--
-- A booking is reserved (the row, with our own event id) before Google is asked (round 2, 5.9).
-- When Google's answer never comes the row stays `booked` with no Meet link, and every other
-- reader took it for a meeting: the client got reminders, Move claimed an invitation went, and a
-- reminder's history entry made Book again refuse it. From this release on the booking sets
-- `confirmed_at` once Google answered and the meeting was saved; reminders, the lead's "booked
-- meeting", the meet link in emails and Move read only confirmed meetings.
--
-- `held_at` (round 4, 5.3): when a press of Book took the reservation and went to ask Google. A
-- second press that finds a reservation held in the last minute waits (`409
-- request_in_progress`) instead of taking it up and sending the client a second invitation; a
-- press that ends without Google's answer lets go of it (null), so Book again takes it up at once.
-- A press takes back only a reservation it still holds.
--
-- Backfill: a meeting made before this release is confirmed when it has a Meet link (only a
-- confirmed booking saves one) or its "Meeting booked" entry on the lead's history (written in
-- the same transaction as the confirmation), at that entry's time, else when it was created.
-- A reservation with neither is left unconfirmed: Google never confirmed it. Idempotent. The
-- history is read through the lead (`sales_timeline_person_idx`), never scanned. The release runs
-- the same UPDATE again once the new api serves (deploy/sql/confirm-meetings.sql), for a meeting
-- the release before booked between this migration and the swap.

set local lock_timeout = '3s';

alter table app.sales_meetings
    add column if not exists confirmed_at timestamptz null,
    add column if not exists held_at timestamptz null;

comment on column app.sales_meetings.confirmed_at is
    'When Google confirmed the booking and it was saved (round 3, 5.2). Null: a reservation whose answer from Google never came; not a meeting to remind, move or show as booked.';

comment on column app.sales_meetings.held_at is
    'When a press of Book took this reservation and asked Google (round 4, 5.3). Another press waits while it is under a minute old; null once that press ended without an answer.';

update app.sales_meetings m
   set confirmed_at = coalesce(
           (select min(t.at) from app.sales_timeline t
             where t.person_id = m.person_id and t.ref_id = m.id and t.kind = 'meeting'
               and t.summary like 'Meeting booked%'),
           m.created_at)
 where m.confirmed_at is null
   and (m.meet_url is not null
        or exists (select 1 from app.sales_timeline t
                    where t.person_id = m.person_id and t.ref_id = m.id and t.kind = 'meeting'
                      and t.summary like 'Meeting booked%'));
