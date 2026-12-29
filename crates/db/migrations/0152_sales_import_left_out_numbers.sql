-- 29 Dec 2026: Indian landline and customer-care numbers are no longer stored. Each import row
-- remembers how many it left out, for the import's summary.
alter table app.sales_import_rows add column left_out_numbers int not null default 0;
