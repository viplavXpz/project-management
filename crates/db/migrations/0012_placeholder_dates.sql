-- Review P-6: milestones created from a template all start dated on the day the project was
-- created. Those dates are placeholders: a plan cannot be sent (`dates_not_set`) while a
-- client-facing milestone still carries them. Editing a milestone's dates clears the mark.

alter table app.milestones add column dates_placeholder boolean not null default false;

grant update (dates_placeholder) on app.milestones to xp_app;
