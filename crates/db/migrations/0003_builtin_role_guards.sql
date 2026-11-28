-- Built-in role guardrails at the DB layer (ruling R17, spec §3 "built-in roles can be copied
-- but not deleted"). These bind xp_app only; the owner (xp_migrator: migrations, bootstrap,
-- fixtures) and the SECURITY DEFINER functions it owns are not blocked.
--
-- 1. xp_app cannot DELETE a built-in role (restrictive policy: such rows match nothing).
-- 2. xp_app cannot change a built-in role's side or project_scope (nor un-mark it built-in),
--    so it cannot widen app.visible_project_ids() for every holder of e.g. Artist. The name
--    stays editable.
-- 3. xp_app cannot INSERT or DELETE capabilities of the built-in Admin role.
-- 4. Other built-ins' capabilities, and custom roles, stay fully editable (Task 9).
--
-- Policies `to xp_app` also apply to members of xp_app, and the dev/test bootstrap grants
-- xp_app to xp_migrator (deploy/initdb/01-roles.sql, for `SET ROLE` in tooling). The
-- restrictive policies therefore exempt `current_user = 'xp_migrator'` explicitly, which also
-- covers SECURITY DEFINER functions owned by xp_migrator. xp_app is not a member of xp_migrator.

-- 1.
create policy app_builtin_not_deletable on app.roles as restrictive for delete to xp_app
    using (not is_builtin or current_user = 'xp_migrator');

-- 2. Invoker trigger function: current_user is the caller (xp_migrator inside definer functions).
create function app.roles_guard_builtin() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if old.is_builtin
       and current_user <> 'xp_migrator'
       and (new.side is distinct from old.side
            or new.project_scope is distinct from old.project_scope
            or new.is_builtin is distinct from old.is_builtin
            or new.builtin_key is distinct from old.builtin_key) then
        raise exception 'side and project scope of built-in role % are fixed', old.builtin_key
            using errcode = '42501';
    end if;
    return new;
end
$$;
revoke all on function app.roles_guard_builtin() from public;
-- Trigger functions cannot be called directly; EXECUTE keeps the uniform "every app function
-- is executable by xp_app and nobody else" invariant checked by the tests.
grant execute on function app.roles_guard_builtin() to xp_app;

create trigger roles_guard_builtin
    before update on app.roles
    for each row execute function app.roles_guard_builtin();

-- 3. Definer helper so the check sees the role regardless of the caller's RLS view of roles.
create function app.role_is_builtin_admin(p_role_id uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (select 1 from app.roles r where r.id = p_role_id and r.builtin_key = 'admin')
$$;
revoke all on function app.role_is_builtin_admin(uuid) from public;
grant execute on function app.role_is_builtin_admin(uuid) to xp_app;

create policy app_admin_caps_fixed_insert on app.role_capabilities as restrictive
    for insert to xp_app
    with check (current_user = 'xp_migrator' or not (select app.role_is_builtin_admin(role_id)));
create policy app_admin_caps_fixed_delete on app.role_capabilities as restrictive
    for delete to xp_app
    using (current_user = 'xp_migrator' or not (select app.role_is_builtin_admin(role_id)));
