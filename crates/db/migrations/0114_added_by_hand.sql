-- Add lead, refreshed (17 Dec 2026): a lead added by hand says where it came from in words.
--
-- Until now Add lead wrote the source `manual` (lowercase, shown as is in the lead's "Came from"
-- and the Leads table's Source). It now writes "Added by hand", or the source the rep typed
-- ("Referral", "Event"). The leads already saved as `manual` say the same from now on.
--
-- Only the word changes: no row's updated_at moves, so no open page reads it as someone's edit.

update app.sales_people set data_source = 'Added by hand' where data_source = 'manual';
