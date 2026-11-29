-- Small additions the planning screens need: client companies can be created by the app role,
-- and their names are unique within a studio (ignoring case).

create unique index client_companies_name_key on app.client_companies (studio_id, lower(name));

grant insert (id, studio_id, name, created_at) on app.client_companies to xp_app;
