//! Find (`GET /api/find`, UI redesign): the few best matches of a text in each group. Every
//! function expects a connection carrying the caller's RLS context (`db::tx::with_user_read_only`),
//! so rows the caller cannot see are simply absent; the API gates each group by the capability
//! of the page that lists it (a role preview reads with the Admin's own context).
//!
//! Each read is its list's own query narrowed to the text: projects as
//! [`crate::projects::list_studio`] (archived ones left out), client companies as
//! [`crate::companies::list`], sales companies and people as the sales lists
//! ([`crate::sales::crm::list`]: people through the same search function,
//! `app.sales_people_search_ids`, whose ids are read again under row-level security), studio
//! people as [`crate::users::list_admin`]. A name that starts with the text comes before one
//! that only contains it, then by name.

use domain::sales::crm::search::phone_digits;
use sqlx::PgConnection;
use uuid::Uuid;

/// The text to find, ready for `like ... escape '\'`: lower-cased, `%`, `_` and `\` escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    /// `%text%`
    contains: String,
    /// `text%`
    starts: String,
    /// The digits of a text that can be part of a phone number (at least three), else `None`.
    digits: Option<String>,
}

/// The characters of `q` that are searched: control characters are dropped.
fn searched(q: &str) -> impl Iterator<Item = char> + '_ {
    q.trim().chars().filter(|c| !c.is_control())
}

/// How many characters of `q` are searched (trimmed, control characters not counted): what the
/// API's length floor and ceiling count, so they agree with what [`Pattern::new`] matches.
pub fn searched_chars(q: &str) -> usize {
    searched(q).count()
}

impl Pattern {
    /// `q` as typed (trimmed here).
    pub fn new(q: &str) -> Self {
        let q = q.trim();
        let mut esc = String::with_capacity(q.len());
        for c in searched(q) {
            if matches!(c, '%' | '_' | '\\') {
                esc.push('\\');
            }
            esc.extend(c.to_lowercase());
        }
        let compact: String = q.chars().filter(|c| !c.is_whitespace()).collect();
        Self {
            contains: format!("%{esc}%"),
            starts: format!("{esc}%"),
            digits: phone_digits(&compact),
        }
    }
}

/// A project of the caller's Projects list.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ProjectHit {
    pub id: Uuid,
    pub name: String,
    pub code: String,
    /// The client company's name.
    pub company: String,
}

/// Active projects (as the Projects list) whose name or code holds the text.
pub async fn projects(
    conn: &mut PgConnection,
    pat: &Pattern,
    limit: i64,
) -> Result<Vec<ProjectHit>, sqlx::Error> {
    sqlx::query_as(
        "select p.id, p.name, p.code, c.name as company \
         from app.projects p \
         join app.client_companies c on c.id = p.client_company_id and c.studio_id = p.studio_id \
         where p.archived_at is null \
           and (lower(p.name) like $1 escape '\\' or lower(p.code) like $1 escape '\\') \
         order by (lower(p.name) like $2 escape '\\' or lower(p.code) like $2 escape '\\') desc, \
                  lower(p.name), p.id \
         limit $3",
    )
    .bind(&pat.contains)
    .bind(&pat.starts)
    .bind(limit)
    .fetch_all(conn)
    .await
}

/// A company (client or sales).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CompanyHit {
    pub id: Uuid,
    pub name: String,
    /// The name starts with the text (ranks first when two groups are merged).
    pub starts: bool,
}

/// Client companies whose name holds the text. The API asks only for holders of
/// `project.create` (who open Clients): the table's policy lets every studio person read it.
pub async fn client_companies(
    conn: &mut PgConnection,
    pat: &Pattern,
    limit: i64,
) -> Result<Vec<CompanyHit>, sqlx::Error> {
    sqlx::query_as(
        "select id, name, lower(name) like $2 escape '\\' as starts \
         from app.client_companies \
         where lower(name) like $1 escape '\\' \
         order by starts desc, lower(name), id \
         limit $3",
    )
    .bind(&pat.contains)
    .bind(&pat.starts)
    .bind(limit)
    .fetch_all(conn)
    .await
}

/// Sales companies (by the sales row rules) whose name holds the text.
pub async fn sales_companies(
    conn: &mut PgConnection,
    pat: &Pattern,
    limit: i64,
) -> Result<Vec<CompanyHit>, sqlx::Error> {
    sqlx::query_as(
        "select c.id, c.name, lower(c.name) like $2 escape '\\' as starts \
         from app.sales_companies c \
         where lower(c.name) like $1 escape '\\' \
         order by starts desc, lower(c.name), c.id \
         limit $3",
    )
    .bind(&pat.contains)
    .bind(&pat.starts)
    .bind(limit)
    .fetch_all(conn)
    .await
}

/// A person in sales.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PersonHit {
    pub id: Uuid,
    pub name: String,
    pub company: Option<String>,
    /// The status key (the API shows its name).
    pub status: String,
}

/// People in sales (by the sales row rules) whose name, email or company name holds the text,
/// or one of whose numbers holds its digits: the People list's search.
pub async fn people(
    conn: &mut PgConnection,
    pat: &Pattern,
    limit: i64,
) -> Result<Vec<PersonHit>, sqlx::Error> {
    sqlx::query_as(
        "select p.id, p.name, c.name as company, p.status \
         from app.sales_people p left join app.sales_companies c on c.id = p.company_id \
         where p.id in (select app.sales_people_search_ids($1, $4)) \
         order by (lower(p.name) like $2 escape '\\') desc, lower(p.name), p.id \
         limit $3",
    )
    .bind(&pat.contains)
    .bind(&pat.starts)
    .bind(limit)
    .bind(pat.digits.as_deref())
    .fetch_all(conn)
    .await
}

/// A studio person (People in Settings).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct StaffHit {
    pub id: Uuid,
    pub name: String,
    /// Their one role (a studio membership or a sales grant).
    pub role: Option<String>,
}

/// Studio-side people of the caller's studio whose name holds the text, or whose email does inside
/// its local part (before the @) or from its start (a whole address typed); never inside the
/// domain, which every colleague shares (R39: "pe" would list everyone at `xperie.nz`). With
/// their role's name. The API asks only for holders of `users.manage`.
pub async fn staff(
    conn: &mut PgConnection,
    pat: &Pattern,
    limit: i64,
) -> Result<Vec<StaffHit>, sqlx::Error> {
    sqlx::query_as(
        "select u.id, u.display_name as name, coalesce(r.name, gr.name) as role \
         from app.users u \
         left join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id \
         left join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id \
         left join app.sales_grants g on g.user_id = u.id and g.studio_id = u.studio_id \
         left join app.roles gr on gr.id = g.role_id and gr.studio_id = g.studio_id \
         where u.studio_id = app.current_studio_id() and u.side = 'studio' \
           and (lower(u.display_name) like $1 escape '\\' \
                or split_part(lower(coalesce(u.email::text, '')), '@', 1) like $1 escape '\\' \
                or lower(coalesce(u.email::text, '')) like $2 escape '\\') \
         order by (lower(u.display_name) like $2 escape '\\') desc, lower(u.display_name), u.id \
         limit $3",
    )
    .bind(&pat.contains)
    .bind(&pat.starts)
    .bind(limit)
    .fetch_all(conn)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_is_trimmed_lower_cased_and_escaped() {
        let p = Pattern::new("  ANITA  ");
        assert_eq!(p, Pattern::new("anita"));
        assert_eq!(p.contains, "%anita%");
        assert_eq!(p.starts, "anita%");
        assert_eq!(p.digits, None);
        assert_eq!(Pattern::new("50%_a\\b").contains, "%50\\%\\_a\\\\b%");
    }

    #[test]
    fn control_characters_are_not_counted() {
        assert_eq!(searched_chars("  ab "), 2);
        assert_eq!(searched_chars("\u{80}\u{80}"), 0);
        assert_eq!(searched_chars("a\u{85}"), 1);
    }

    #[test]
    fn a_number_is_searched_by_its_digits() {
        assert_eq!(Pattern::new("98765").digits.as_deref(), Some("98765"));
        assert_eq!(Pattern::new("+91 98765").digits.as_deref(), Some("9198765"));
        assert_eq!(Pattern::new("98").digits, None);
        assert_eq!(Pattern::new("a98765").digits, None);
    }
}
