-- QA fix I5 (Wave 2, task I4 step 3): onboarding no longer writes the client contacts into the
-- draft project's studio note. That note is the project's one line for the client ("Note to
-- the client"), so the sales contacts' names and phones were set to reach the client. The
-- contacts now go in the body of the "Sales onboarded …" notice, which only the studio's Admins
-- and Leads get (the ones who will invite the client, design §11). The project starts with no
-- note. Same checks and the same notice otherwise; the note parameter becomes the notice's body.

drop function app.sales_onboard_project(uuid, uuid, uuid, text, text, text, text, timestamptz);

create function app.sales_onboard_project(
    p_sales_company uuid, p_client_company uuid, p_project uuid, p_code text, p_name text,
    p_notice_title text, p_notice_body text, p_now timestamptz
) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_user uuid := app.current_user_id();
    v_rows int;
begin
    if v_studio is null or v_user is null or not app.sales_has_cap('sales.use') then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    if not exists (
        select 1 from app.sales_companies c
        where c.id = p_sales_company and c.studio_id = v_studio
          and (app.sales_sees_all() or c.owner_id = v_user)
    ) then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    if not exists (select 1 from app.client_companies cc
                   where cc.id = p_client_company and cc.studio_id = v_studio) then
        raise exception 'sales_not_found' using errcode = '23503';
    end if;
    insert into app.projects (id, studio_id, client_company_id, code, name, round_limit,
                              feedback_send_mode, created_at, updated_at)
    values (p_project, v_studio, p_client_company, p_code, p_name, 3, 'any_member', p_now, p_now)
    on conflict do nothing;
    get diagnostics v_rows = row_count;
    if v_rows = 0 then
        return false;
    end if;
    insert into app.notifications (studio_id, user_id, event, category, project_id, title, body,
                                   target, created_at)
    select v_studio, u.id, 'sales_onboarded', 'my_work', p_project, p_notice_title,
           coalesce(p_notice_body, ''), '/projects/' || p_project::text, p_now
    from app.users u
    join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
    where u.studio_id = v_studio and u.status = 'active' and u.side = 'studio'
      and u.id <> v_user
      and exists (select 1 from app.role_capabilities rc
                  where rc.role_id = m.role_id and rc.studio_id = m.studio_id
                    and rc.cap_key = 'project.create')
      and (not m.is_freelancer or m.access_ends_on >= (p_now at time zone 'Asia/Kolkata')::date);
    return true;
end
$$;
revoke all on function app.sales_onboard_project(uuid, uuid, uuid, text, text, text, text, timestamptz) from public;
grant execute on function app.sales_onboard_project(uuid, uuid, uuid, text, text, text, text, timestamptz) to xp_app;
