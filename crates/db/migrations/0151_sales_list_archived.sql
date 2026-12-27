-- The owner's Imports lists page (27 Dec): a list can be archived. An archived list leaves the
-- calling order, hands out no fresh leads (the top-up's pool and the lead board's fresh counts
-- skip its people) and sits in a folded "Archived" section of the Imports page with Unarchive.
-- Its people stay as they are: those already with a rep keep being worked.
--
-- Expand-only: one nullable column (no table rewrite, no default); nothing dropped or renamed.
-- The release before selects its columns by name and never reads it. Locks are waited for at
-- most 3 s, so a slow reader cannot stall the site behind this. Re-runnable: the column is added
-- only if missing.

set local lock_timeout = '3s';

alter table app.sales_lists
    add column if not exists archived_at timestamptz null;

comment on column app.sales_lists.archived_at is
    'When the list was archived (Imports page, 27 Dec 2026): out of the calling order and hands out no fresh leads. Null: not archived.';
