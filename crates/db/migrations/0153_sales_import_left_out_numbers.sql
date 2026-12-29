-- 29 Dec 2026: Indian landline and customer-care numbers are no longer stored. Each import row
-- remembers how many it left out, for the import's summary.
alter table app.sales_import_rows add column left_out_numbers int not null default 0;

-- Apollo sent this wait only numbers that are not stored: a lead it leaves with no number to call
-- is still closed when the wait ends.
alter table app.sales_apollo_fetch_people add column left_out_numbers boolean not null default false;
