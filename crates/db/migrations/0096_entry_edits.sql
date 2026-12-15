-- CRM feedback, 14 Dec: people edit their own history entries ("like Slack"). An edited entry
-- shows "(edited)"; its earlier text stays in data.edits for audit.
alter table app.sales_timeline add column edited_at timestamptz null;
