-- UX review 15 Dec, item 11.2 (the part lane D left): when the studio writes why a step is late,
-- it can also say when it now expects it. The client's "Running late" line then reads "We now
-- expect it by Thu 17 Dec." The reason stays the studio note (owner answer 5); the date rides on
-- the same row, so a newer note (or a cleared one) replaces both together.
--
-- Table-level grants (select, insert for xp_app) and the row policies of 0006/0009 cover the new
-- column; nothing else changes.
alter table app.studio_notes add column expected_on date;

-- A date without words would tell the client nothing: only a note with a body carries one.
alter table app.studio_notes
    add constraint studio_notes_expected_needs_body check (expected_on is null or body <> '');
