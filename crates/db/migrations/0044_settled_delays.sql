-- UX redesign S2: the studio home lists a client's late answer until somebody decides what it
-- does to the dates. Asking the client for a new date settles it by itself; "the dates stay as
-- they are" needs a place: these two columns. No function is redefined.

alter table app.client_delay_flags
    add column settled_at timestamptz null,
    add column settled_by uuid null,
    add constraint client_delay_flags_settled_by_fkey
        foreign key (settled_by, studio_id) references app.users (id, studio_id),
    add constraint client_delay_flags_settled_check
        check ((settled_at is null) = (settled_by is null));
create index client_delay_flags_settled_by_idx on app.client_delay_flags (settled_by)
    where settled_by is not null;

-- Only these two columns: a flag stays the evidence it was. The studio-only policy
-- app_studio_visible (0006) already covers updates; the archived guard (0037) too.
grant update (settled_at, settled_by) on app.client_delay_flags to xp_app;

-- The daily summary lists the same things as the studio home, "invited, not signed in" among
-- them. The notifier still may not read app.invitations (the addresses in it are not its
-- business): it asks for who has a live invitation and since when, and nothing else. A studio
-- user gets the same answer for the projects they can see, rows policy app_studio (0032) shows
-- them anyway; a client user gets nothing.
create function app.live_client_invitations(p_projects uuid[])
returns table (project_id uuid, user_id uuid, invitation_id uuid, invited_at timestamptz,
               expires_at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select distinct on (i.project_id, i.user_id)
           i.project_id, i.user_id, i.id, i.created_at, i.expires_at
    from app.invitations i
    where i.project_id = any(p_projects) and i.side = 'client'
      and i.accepted_at is null and i.revoked_at is null
      and (app.session_is_notifier()
           or (app.current_side() = 'studio'
               and i.studio_id = app.current_studio_id()
               and i.project_id in (select app.visible_project_ids())))
    order by i.project_id, i.user_id, i.created_at desc
$$;
revoke all on function app.live_client_invitations(uuid[]) from public;
grant execute on function app.live_client_invitations(uuid[]) to xp_app, xp_notifier;

-- Slice S1 (0043) keeps "made, waiting for the next version" marks in app.comment_done. The daily
-- summary counts comments as the studio home does, so the notifier reads the marks too. Skipped
-- while S1 is not in the branch.
do $$
begin
    if to_regclass('app.comment_done') is not null then
        create policy notifier_select on app.comment_done as permissive for select to xp_notifier
            using (true);
        grant select on app.comment_done to xp_notifier;
    end if;
end
$$;
