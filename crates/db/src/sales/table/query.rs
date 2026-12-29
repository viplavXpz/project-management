//! People and Companies pages with the filters and the sort in SQL, keyset-paged on (sort value,
//! id) with empty values last, and the counts under the same row rules. Every value is a bound
//! parameter; the SQL pieces are fixed text chosen by column id.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use domain::sales::crm::search::phone_digits;
use domain::sales::table::{Choices, Condition, Filter, Sort};
use sqlx::{PgConnection, Postgres, QueryBuilder};
use uuid::Uuid;

use super::{Ctx, PageCursor, TableQuery};

/// Most rows of a page.
pub const MAX_LIMIT: i64 = 100;

// ---------------------------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------------------------

/// One row of the People table (and the fields Today's rows borrow).
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TablePerson {
    pub id: Uuid,
    pub name: String,
    pub job_title: Option<String>,
    pub company_id: Option<Uuid>,
    pub company_name: Option<String>,
    pub status: String,
    pub lane: String,
    pub follow_up_on: Option<NaiveDate>,
    pub follow_up_time: Option<NaiveTime>,
    /// The next action and what we are waiting for (CRM feedback, 14 Dec).
    pub follow_up_action: Option<String>,
    pub waiting_for: Option<String>,
    pub main_phone: Option<String>,
    pub country: Option<String>,
    pub time_zone: Option<String>,
    pub tries: i32,
    pub parked: bool,
    pub last_activity_at: Option<DateTime<Utc>>,
    pub owner_id: Option<Uuid>,
    pub sdr_id: Option<Uuid>,
    pub updated_at: DateTime<Utc>,
    pub last_call_at: Option<DateTime<Utc>>,
    pub email: Option<String>,
    pub linkedin_url: Option<String>,
    pub location: Option<String>,
    pub list_id: Option<Uuid>,
    pub list_name: Option<String>,
    pub data_source: Option<String>,
    pub added_at: DateTime<Utc>,
    pub parked_at: Option<DateTime<Utc>>,
    pub do_not_contact: bool,
    pub whatsapp_opt_out: bool,
    pub email_opt_out: bool,
    /// `india` or `international` (22 Dec 2026).
    pub market: String,
    /// The lead's country and number fit its market (else flagged, never moved).
    pub market_fit: bool,
    /// The sort value as text (the next cursor is made from the last row's).
    pub sort_val: Option<String>,
}

/// Does a lead's country (else its company's) and main number fit its market? Only a valid main
/// number counts. SQL over the People aliases `p`, `c` and `mp` (`mp.e164`, `mp.valid`;
/// `domain::sales::market::fits`).
pub const MARKET_FIT: &str = "(case when p.market = 'india' \
       then coalesce(coalesce(p.country, c.country)::text = 'IN', true) \
            and coalesce(mp.e164 like '+91%' or not mp.valid, true) \
       else coalesce(coalesce(p.country, c.country)::text <> 'IN', true) \
            and coalesce(mp.e164 not like '+91%' or not mp.valid, true) end)";

/// One row of the Companies table.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TableCompany {
    pub id: Uuid,
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    /// `None`: a prospect.
    pub client_since: Option<DateTime<Utc>>,
    /// How many reps have people there (among the people the caller sees).
    pub rep_count: i64,
    pub people_count: i64,
    pub open_leads: i64,
    pub last_activity_at: Option<DateTime<Utc>>,
    pub added_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub sort_val: Option<String>,
}

const PERSON_SELECT: &str = "select p.id, p.name, p.job_title, p.company_id, c.name as company_name, \
     p.status, p.lane, p.follow_up_on, p.follow_up_time, p.follow_up_action, p.waiting_for, \
     mp.e164 as main_phone, \
     p.country::text as country, p.time_zone, p.tries, (p.parked_at is not null) as parked, \
     p.last_activity_at, p.owner_id, p.sdr_id, p.updated_at, p.last_call_at, \
     p.email::text as email, p.linkedin_url, p.location, p.list_id, l.name as list_name, \
     p.data_source, p.created_at as added_at, p.parked_at, p.do_not_contact, \
     p.whatsapp_opt_out, p.email_opt_out, p.market, \
     (case when p.market = 'india' \
       then coalesce(coalesce(p.country, c.country)::text = 'IN', true) \
            and coalesce(mp.e164 like '+91%' or not mp.valid, true) \
       else coalesce(coalesce(p.country, c.country)::text <> 'IN', true) \
            and coalesce(mp.e164 not like '+91%' or not mp.valid, true) end) as market_fit";

const COMPANY_SELECT: &str = "select c.id, c.name, c.website, c.location, c.country::text as country, \
     s.segment, s.sub_segment, c.client_since, coalesce(agg.reps, 0) as rep_count, \
     coalesce(agg.people, 0) as people_count, coalesce(agg.open_leads, 0) as open_leads, \
     agg.last_activity as last_activity_at, c.created_at as added_at, \
     greatest(c.updated_at, coalesce(s.updated_at, c.updated_at)) as updated_at";

// ---------------------------------------------------------------------------------------------
// FROM
// ---------------------------------------------------------------------------------------------

/// Which optional joins a query needs (the cost is only paid when a filter or the sort asks).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Joins {
    pub status: bool,
    pub owner: bool,
    pub booker: bool,
    pub note: bool,
    /// The sent emails' count and latest (`em`).
    pub mail: bool,
}

/// The joins the filters and the sort of a People query need.
pub fn people_joins(filters: &[Filter], sort: Option<&Sort>) -> Joins {
    let mut j = Joins::default();
    // Only the text of the last note needs a join; a choice is filtered by id.
    if filters.iter().any(|f| f.column == "last_note") {
        j.note = true;
    }
    if filters
        .iter()
        .any(|f| matches!(f.column.as_str(), "last_email" | "emails_sent"))
    {
        j.mail = true;
    }
    if let Some(s) = sort {
        match s.column.as_str() {
            "last_note" => j.note = true,
            "owner" => j.owner = true,
            "booked_by" => j.booker = true,
            "status" => j.status = true,
            "last_email" | "emails_sent" => j.mail = true,
            _ => {}
        }
    }
    j
}

/// ` from app.sales_people p left join ...` with the aliases `c` (company), `l` (list), `mp`
/// (main number) and, as asked, `st`, `ou`, `bu` and `ln` (last note, one lateral join).
pub fn push_people_from(q: &mut QueryBuilder<'_, Postgres>, j: Joins) {
    q.push(
        " from app.sales_people p \
         left join app.companies c on c.id = p.company_id \
         left join app.sales_lists l on l.id = p.list_id \
         left join lateral (select ph.e164, ph.valid from app.sales_phones ph \
                            where ph.person_id = p.id and ph.is_main limit 1) mp on true",
    );
    if j.status {
        q.push(
            " left join app.sales_statuses st on st.studio_id = p.studio_id and st.code = p.status",
        );
    }
    if j.owner {
        q.push(" left join app.users ou on ou.id = p.owner_id");
    }
    if j.booker {
        q.push(" left join app.users bu on bu.id = p.sdr_id");
    }
    if j.note {
        q.push(
            " left join lateral (select case when t.kind = 'note' then t.summary \
                                        else btrim(t.data ->> 'remark') end as text \
                                 from app.sales_timeline t \
                                 where t.person_id = p.id \
                                   and (t.kind = 'note' \
                                        or (t.kind = 'call' and coalesce(btrim(t.data ->> 'remark'), '') <> '')) \
                                 order by t.at desc, t.id desc limit 1) ln on true",
        );
    }
    if j.mail {
        q.push(
            " left join lateral (select count(*) as sent, max(em_m.at) as last_at \
                                 from app.sales_email_threads em_t \
                                 join app.sales_email_messages em_m on em_m.thread_id = em_t.id \
                                 where em_t.person_id = p.id and em_m.direction = 'out' \
                                   and not em_m.reminder) em on true",
        );
    }
}

/// ` from app.companies c left join app.company_sales s ... left join lateral (...) agg`.
/// `_owner` is kept for the callers' shape: a company has no owner since 15 Dec.
pub fn push_companies_from(q: &mut QueryBuilder<'_, Postgres>, _owner: bool) {
    q.push(
        " from app.companies c \
         left join app.company_sales s on s.company_id = c.id \
         left join lateral (select count(*) as people, count(distinct p.owner_id) as reps, \
                                   count(*) filter (where p.parked_at is null and p.lane <> 'closed') as open_leads, \
                                   max(p.last_activity_at) as last_activity \
                            from app.sales_people p where p.company_id = c.id) agg on true",
    );
}

// ---------------------------------------------------------------------------------------------
// Filters
// ---------------------------------------------------------------------------------------------

fn like_of(t: &str) -> String {
    let mut out = String::from("%");
    for c in t.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

fn push_text(q: &mut QueryBuilder<'_, Postgres>, expr: &str, cond: &Condition) {
    match cond {
        Condition::Contains(t) => {
            q.push(format!("coalesce({expr} ilike "))
                .push_bind(like_of(t))
                .push(" escape '\\', false)");
        }
        Condition::NotContains(t) => {
            q.push(format!("coalesce({expr} not ilike "))
                .push_bind(like_of(t))
                .push(" escape '\\', true)");
        }
        Condition::Empty => {
            q.push(format!("coalesce(btrim({expr}), '') = ''"));
        }
        Condition::NotEmpty => {
            q.push(format!("coalesce(btrim({expr}), '') <> ''"));
        }
        _ => {
            q.push("false");
        }
    }
}

/// The type of a choice column's ids.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ids {
    Text,
    Uuid,
}

fn push_in_list(q: &mut QueryBuilder<'_, Postgres>, expr: &str, ids: Ids, values: &[String]) {
    match ids {
        Ids::Text => {
            q.push(format!("coalesce({expr} = any("))
                .push_bind(values.to_vec())
                .push("), false)");
        }
        Ids::Uuid => {
            let uuids: Vec<Uuid> = values
                .iter()
                .filter_map(|v| Uuid::parse_str(v).ok())
                .collect();
            q.push(format!("coalesce({expr} = any("))
                .push_bind(uuids)
                .push("), false)");
        }
    }
}

fn push_choice(
    q: &mut QueryBuilder<'_, Postgres>,
    expr: &str,
    ids: Ids,
    ch: &Choices,
    negate: bool,
    resolve: &dyn Fn(&str) -> String,
) {
    let values: Vec<String> = ch.ids.iter().map(|i| resolve(i)).collect();
    let has_ids = !values.is_empty();
    if !negate {
        match (has_ids, ch.none) {
            (true, true) => {
                q.push("(");
                push_in_list(q, expr, ids, &values);
                q.push(format!(" or {expr} is null)"));
            }
            (true, false) => push_in_list(q, expr, ids, &values),
            (false, true) => {
                q.push(format!("{expr} is null"));
            }
            (false, false) => {
                q.push("false");
            }
        }
    } else {
        // none_of: not one of the ids; with `_none` it also has a value.
        match (has_ids, ch.none) {
            (true, true) => {
                q.push(format!("({expr} is not null and not "));
                push_in_list(q, expr, ids, &values);
                q.push(")");
            }
            (true, false) => {
                q.push("(not ");
                push_in_list(q, expr, ids, &values);
                q.push(")");
            }
            (false, true) => {
                q.push(format!("{expr} is not null"));
            }
            (false, false) => {
                q.push("true");
            }
        }
    }
}

fn push_choice_of(q: &mut QueryBuilder<'_, Postgres>, expr: &str, ids: Ids, c: &Condition) {
    match c {
        Condition::AnyOf(ch) => push_choice(q, expr, ids, ch, false, &|i| i.to_string()),
        Condition::NoneOf(ch) => push_choice(q, expr, ids, ch, true, &|i| i.to_string()),
        _ => {
            q.push("false");
        }
    }
}

/// How a date condition reads the column.
enum DateExpr<'a> {
    /// A `date` column.
    Day(&'a str),
    /// A moment, read as the caller's calendar day.
    Moment(&'a str),
}

fn push_day(q: &mut QueryBuilder<'_, Postgres>, e: &DateExpr<'_>, ctx: &Ctx<'_>) {
    match e {
        DateExpr::Day(x) => {
            q.push((*x).to_string());
        }
        DateExpr::Moment(x) => {
            q.push(format!("(({x}) at time zone "))
                .push_bind(ctx.zone.to_string())
                .push(")::date");
        }
    }
}

fn push_date(q: &mut QueryBuilder<'_, Postgres>, e: DateExpr<'_>, cond: &Condition, ctx: &Ctx<'_>) {
    let day = |q: &mut QueryBuilder<'_, Postgres>| push_day(q, &e, ctx);
    match cond {
        Condition::DateEmpty => {
            let (DateExpr::Day(x) | DateExpr::Moment(x)) = &e;
            q.push(format!("{x} is null"));
        }
        Condition::Today => {
            day(q);
            q.push(" = ").push_bind(ctx.today);
        }
        Condition::Late => {
            day(q);
            q.push(" < ").push_bind(ctx.today);
        }
        Condition::Next7 => {
            day(q);
            q.push(" between ")
                .push_bind(ctx.today)
                .push(" and ")
                .push_bind(ctx.today + chrono::Days::new(7));
        }
        Condition::Last7 => {
            day(q);
            q.push(" between ")
                .push_bind(ctx.today - chrono::Days::new(7))
                .push(" and ")
                .push_bind(ctx.today);
        }
        Condition::Last30 => {
            day(q);
            q.push(" between ")
                .push_bind(ctx.today - chrono::Days::new(30))
                .push(" and ")
                .push_bind(ctx.today);
        }
        Condition::Before(d) => {
            day(q);
            q.push(" < ").push_bind(*d);
        }
        Condition::After(d) => {
            day(q);
            q.push(" > ").push_bind(*d);
        }
        Condition::Between(a, b) => {
            day(q);
            q.push(" between ")
                .push_bind(*a)
                .push(" and ")
                .push_bind(*b);
        }
        _ => {
            q.push("false");
        }
    }
}

fn push_number(q: &mut QueryBuilder<'_, Postgres>, expr: &str, cond: &Condition) {
    match cond {
        Condition::Eq(n) => {
            q.push(format!("{expr} = ")).push_bind(*n);
        }
        Condition::Gte(n) => {
            q.push(format!("{expr} >= ")).push_bind(*n);
        }
        Condition::Lte(n) => {
            q.push(format!("{expr} <= ")).push_bind(*n);
        }
        Condition::NumBetween(a, b) => {
            q.push(format!("{expr} between "))
                .push_bind(*a)
                .push(" and ")
                .push_bind(*b);
        }
        _ => {
            q.push("false");
        }
    }
}

fn push_yes_no(q: &mut QueryBuilder<'_, Postgres>, expr: &str, cond: &Condition) {
    match cond {
        Condition::Yes => q.push(format!("({expr})")),
        Condition::No => q.push(format!("not ({expr})")),
        _ => q.push("false"),
    };
}

fn push_main_number(q: &mut QueryBuilder<'_, Postgres>, c: &Condition) {
    match c {
        Condition::Contains(t) | Condition::NotContains(t) => {
            let negate = matches!(c, Condition::NotContains(_));
            let digits: String = t.chars().filter(char::is_ascii_digit).collect();
            if digits.is_empty() {
                push_text(q, "mp.e164", c);
                return;
            }
            q.push(if negate {
                "coalesce(regexp_replace(mp.e164, '\\D', '', 'g') not like "
            } else {
                "coalesce(regexp_replace(mp.e164, '\\D', '', 'g') like "
            })
            .push_bind(format!("%{digits}%"))
            .push(if negate { ", true)" } else { ", false)" });
        }
        _ => push_text(q, "mp.e164", c),
    }
}

/// One People filter as ` and (...)`. A column that is not a People filter matches everything
/// (the parser has refused it already).
pub fn push_person_filter(q: &mut QueryBuilder<'_, Postgres>, f: &Filter, ctx: &Ctx<'_>) {
    q.push(" and (");
    let c = &f.condition;
    let statuses = ctx.statuses;
    match f.column.as_str() {
        "name" => push_text(q, "p.name", c),
        "company" => push_text(q, "c.name", c),
        "job_title" => push_text(q, "p.job_title", c),
        "last_note" => push_text(q, "ln.text", c),
        "email" => push_text(q, "p.email::text", c),
        "linkedin" => push_text(q, "p.linkedin_url", c),
        "location" => push_text(q, "p.location", c),
        "time_zone" => push_text(q, "p.time_zone", c),
        "main_number" => push_main_number(q, c),
        "status" => match c {
            Condition::AnyOf(ch) | Condition::NoneOf(ch) => push_choice(
                q,
                "p.status",
                Ids::Text,
                ch,
                matches!(c, Condition::NoneOf(_)),
                &|i| statuses.key_of(i).unwrap_or_else(|| i.to_string()),
            ),
            _ => {
                q.push("false");
            }
        },
        "stage" => push_choice_of(q, "p.lane", Ids::Text, c),
        "owner" => push_choice_of(q, "p.owner_id", Ids::Uuid, c),
        "booked_by" => push_choice_of(q, "p.sdr_id", Ids::Uuid, c),
        "list" => push_choice_of(q, "p.list_id", Ids::Uuid, c),
        "country" => push_choice_of(q, "nullif(p.country::text, '')", Ids::Text, c),
        "source" => push_choice_of(q, "nullif(btrim(p.data_source), '')", Ids::Text, c),
        "follow_up" => push_date(q, DateExpr::Day("p.follow_up_on"), c, ctx),
        "waiting_for" => push_text(q, "p.waiting_for", c),
        "last_activity" => push_date(q, DateExpr::Moment("p.last_activity_at"), c, ctx),
        "last_call" => push_date(q, DateExpr::Moment("p.last_call_at"), c, ctx),
        "added_on" => push_date(q, DateExpr::Moment("p.created_at"), c, ctx),
        "last_email" => push_date(q, DateExpr::Moment("em.last_at"), c, ctx),
        "emails_sent" => push_number(q, "coalesce(em.sent, 0)", c),
        "never_emailed" => push_yes_no(
            q,
            "not exists (select 1 from app.sales_email_threads ne_t \
             join app.sales_email_messages ne_m on ne_m.thread_id = ne_t.id \
             where ne_t.person_id = p.id and ne_m.direction = 'out' and not ne_m.reminder)",
            c,
        ),
        "parked_on" => push_date(q, DateExpr::Moment("p.parked_at"), c, ctx),
        "tries" => push_number(q, "p.tries", c),
        "parked" => push_yes_no(q, "p.parked_at is not null", c),
        "do_not_contact" => push_yes_no(q, "p.do_not_contact", c),
        "no_whatsapp" => push_yes_no(q, "p.whatsapp_opt_out", c),
        "no_email" => push_yes_no(q, "p.email_opt_out", c),
        "has_email" => push_yes_no(q, "coalesce(btrim(p.email::text), '') <> ''", c),
        "needs_email" => push_yes_no(q, crate::sales::email::NEEDS_EMAIL_SQL, c),
        "has_number" => push_yes_no(
            q,
            "exists (select 1 from app.sales_phones hp where hp.person_id = p.id \
             and (hp.usable or not hp.valid))",
            c,
        ),
        "market" => push_choice_of(q, "p.market", Ids::Text, c),
        "market_fit" => push_yes_no(q, MARKET_FIT, c),
        _ => {
            q.push("true");
        }
    }
    q.push(")");
}

/// A company has no market (22 Dec 2026): any of the markets is "has a lead the caller sees in
/// one of them", none of them "has none in any of them". `_none` is "has no lead at all" (the
/// India tab lists those, 29 Dec).
fn push_company_market(q: &mut QueryBuilder<'_, Postgres>, c: &Condition) {
    let (ch, negate) = match c {
        Condition::AnyOf(ch) => (ch, false),
        Condition::NoneOf(ch) => (ch, true),
        _ => {
            q.push("false");
            return;
        }
    };
    if negate {
        q.push("not ");
    }
    q.push(
        "(exists (select 1 from app.sales_people pm where pm.company_id = c.id and pm.market = any(",
    )
    .push_bind(ch.ids.clone())
    .push("))");
    if ch.none {
        q.push(" or not exists (select 1 from app.sales_people pn where pn.company_id = c.id)");
    }
    q.push(")");
}

/// One Companies filter as ` and (...)`.
pub fn push_company_filter(q: &mut QueryBuilder<'_, Postgres>, f: &Filter, ctx: &Ctx<'_>) {
    q.push(" and (");
    let c = &f.condition;
    match f.column.as_str() {
        "name" => push_text(q, "c.name", c),
        "segment" => push_text(q, "s.segment", c),
        "website" => push_text(q, "c.website", c),
        "location" => push_text(q, "c.location", c),
        "people" => push_number(q, "coalesce(agg.people, 0)", c),
        "open_leads" => push_number(q, "coalesce(agg.open_leads, 0)", c),
        "reps" => push_number(q, "coalesce(agg.reps, 0)", c),
        "stage" => push_choice_of(
            q,
            "case when c.client_since is null then 'prospect' else 'client' end",
            Ids::Text,
            c,
        ),
        "country" => push_choice_of(q, "nullif(c.country::text, '')", Ids::Text, c),
        "last_activity" => push_date(q, DateExpr::Moment("agg.last_activity"), c, ctx),
        "added_on" => push_date(q, DateExpr::Moment("c.created_at"), c, ctx),
        // Companies with at least one lead (the caller sees) in the market.
        "market" => push_company_market(q, c),
        _ => {
            q.push("true");
        }
    }
    q.push(")");
}

/// ` and p.id in (...)` for each search word (the trigram definer function, as today's list).
fn push_person_terms(q: &mut QueryBuilder<'_, Postgres>, terms: &[String]) {
    for term in terms {
        q.push(" and p.id in (select app.sales_people_search_ids(")
            .push_bind(format!("%{term}%"))
            .push(", ")
            .push_bind(phone_digits(term))
            .push("))");
    }
}

fn push_company_terms(q: &mut QueryBuilder<'_, Postgres>, terms: &[String]) {
    for term in terms {
        q.push(" and lower(c.name) like ")
            .push_bind(format!("%{term}%"))
            .push(" escape '\\'");
    }
}

/// ` where true and ...` for a People query.
pub fn push_people_where(q: &mut QueryBuilder<'_, Postgres>, tq: &TableQuery, ctx: &Ctx<'_>) {
    q.push(" where true");
    push_person_terms(q, &tq.terms);
    for f in &tq.filters {
        push_person_filter(q, f, ctx);
    }
}

pub fn push_companies_where(q: &mut QueryBuilder<'_, Postgres>, tq: &TableQuery, ctx: &Ctx<'_>) {
    q.push(" where true");
    push_company_terms(q, &tq.terms);
    for f in &tq.filters {
        push_company_filter(q, f, ctx);
    }
}

// ---------------------------------------------------------------------------------------------
// Sort
// ---------------------------------------------------------------------------------------------

/// The SQL of a sort key and the type its text form is cast back to in the keyset.
#[derive(Debug, Clone)]
pub struct SortSpec {
    pub expr: String,
    pub cast: &'static str,
}

fn text_key(x: &str) -> SortSpec {
    SortSpec {
        expr: format!("nullif(lower(btrim({x})), '')"),
        cast: "text",
    }
}

fn moment(x: &str) -> SortSpec {
    SortSpec {
        expr: x.to_string(),
        cast: "timestamptz",
    }
}

fn int(x: &str) -> SortSpec {
    SortSpec {
        expr: format!("({x})::bigint"),
        cast: "bigint",
    }
}

fn flag(x: &str) -> SortSpec {
    SortSpec {
        expr: format!("(case when {x} then 1 else 0 end)::bigint"),
        cast: "bigint",
    }
}

/// The sort key of a People column; `None` for one that cannot be sorted.
pub fn person_sort(column: &str) -> Option<SortSpec> {
    Some(match column {
        "name" => SortSpec {
            expr: "lower(p.name)".into(),
            cast: "text",
        },
        "company" => text_key("c.name"),
        "job_title" => text_key("p.job_title"),
        "status" => int("st.position"),
        "stage" => int("case p.lane when 'working' then 0 when 'meeting' then 1 else 2 end"),
        "follow_up" => SortSpec {
            expr: "(p.follow_up_on + coalesce(p.follow_up_time, time '00:00'))".into(),
            cast: "timestamp",
        },
        "last_note" => text_key("ln.text"),
        "tries" => int("p.tries"),
        "last_activity" => moment("p.last_activity_at"),
        "last_call" => moment("p.last_call_at"),
        "owner" => text_key("ou.display_name"),
        "booked_by" => text_key("bu.display_name"),
        "country" => text_key("p.country::text"),
        "main_number" => text_key("mp.e164"),
        "email" => text_key("p.email::text"),
        "list" => text_key("l.name"),
        "source" => text_key("p.data_source"),
        "added_on" => moment("p.created_at"),
        "parked" => flag("p.parked_at is not null"),
        "parked_on" => moment("p.parked_at"),
        "do_not_contact" => flag("p.do_not_contact"),
        "no_whatsapp" => flag("p.whatsapp_opt_out"),
        "no_email" => flag("p.email_opt_out"),
        "linkedin" => text_key("p.linkedin_url"),
        "location" => text_key("p.location"),
        "time_zone" => text_key("p.time_zone"),
        "market" => text_key("p.market"),
        "last_email" => moment("em.last_at"),
        "emails_sent" => int("coalesce(em.sent, 0)"),
        _ => return None,
    })
}

/// Whether a cursor's value can be this sort key's: a number, date or moment key holds only
/// digits, spaces and `-:.+`, as the server writes them. Postgres would read 'yesterday', 'now'
/// or 'epoch' as dates, so a crafted cursor must not reach it with letters.
pub fn cursor_value_fits(spec: &SortSpec, value: &str) -> bool {
    spec.cast == "text"
        || value
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '-' | ':' | '.' | '+'))
}

pub fn company_sort(column: &str) -> Option<SortSpec> {
    Some(match column {
        "name" => SortSpec {
            expr: "lower(c.name)".into(),
            cast: "text",
        },
        "people" => int("coalesce(agg.people, 0)"),
        "open_leads" => int("coalesce(agg.open_leads, 0)"),
        "reps" => int("coalesce(agg.reps, 0)"),
        "stage" => int("case when c.client_since is null then 0 else 1 end"),
        "country" => text_key("c.country::text"),
        "segment" => text_key("s.segment"),
        "website" => text_key("c.website"),
        "location" => text_key("c.location"),
        "last_activity" => moment("agg.last_activity"),
        "added_on" => moment("c.created_at"),
        _ => return None,
    })
}

/// ` and (after the cursor)`: keyset on (key, id), empty keys last, id ascending in both
/// directions.
fn push_keyset(
    q: &mut QueryBuilder<'_, Postgres>,
    spec: &SortSpec,
    desc: bool,
    cur: &PageCursor,
    id: &str,
) {
    let e = &spec.expr;
    let cast = spec.cast;
    let op = if desc { "<" } else { ">" };
    match &cur.value {
        Some(v) => {
            q.push(format!(" and (({e}) {op} "))
                .push_bind(v.clone())
                .push(format!("::{cast} or (({e}) = "))
                .push_bind(v.clone())
                .push(format!("::{cast} and {id} > "))
                .push_bind(cur.id)
                .push(format!(") or ({e}) is null)"));
        }
        None => {
            q.push(format!(" and (({e}) is null and {id} > "))
                .push_bind(cur.id)
                .push(")");
        }
    }
}

fn push_order(
    q: &mut QueryBuilder<'_, Postgres>,
    spec: &SortSpec,
    desc: bool,
    id: &str,
    limit: i64,
) {
    q.push(format!(
        " order by ({}) {} nulls last, {id} asc limit ",
        spec.expr,
        if desc { "desc" } else { "asc" }
    ))
    .push_bind(limit + 1);
}

fn clamp(limit: i64) -> i64 {
    limit.clamp(1, MAX_LIMIT)
}

fn next_cursor(sort: &Sort, last: Option<(Option<String>, Uuid)>) -> Option<PageCursor> {
    last.map(|(value, id)| PageCursor {
        column: sort.column.clone(),
        desc: sort.desc,
        value,
        id,
    })
}

// ---------------------------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------------------------

/// A page of people for the query, `limit + 1` rows read to know whether another follows.
pub async fn people_page(
    conn: &mut PgConnection,
    tq: &TableQuery,
    ctx: &Ctx<'_>,
    after: Option<&PageCursor>,
    limit: i64,
) -> Result<(Vec<TablePerson>, Option<PageCursor>), sqlx::Error> {
    let limit = clamp(limit);
    let spec = person_sort(&tq.sort.column).unwrap_or_else(|| person_sort("name").expect("name"));
    let joins = people_joins(&tq.filters, Some(&tq.sort));
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new(PERSON_SELECT);
    q.push(format!(", ({})::text as sort_val", spec.expr));
    push_people_from(&mut q, joins);
    push_people_where(&mut q, tq, ctx);
    if let Some(c) = after {
        push_keyset(&mut q, &spec, tq.sort.desc, c, "p.id");
    }
    push_order(&mut q, &spec, tq.sort.desc, "p.id", limit);
    let mut rows: Vec<TablePerson> = q.build_query_as().fetch_all(conn).await?;
    let next = if rows.len() as i64 > limit {
        rows.truncate(limit as usize);
        next_cursor(&tq.sort, rows.last().map(|r| (r.sort_val.clone(), r.id)))
    } else {
        None
    };
    Ok((rows, next))
}

pub async fn companies_page(
    conn: &mut PgConnection,
    tq: &TableQuery,
    ctx: &Ctx<'_>,
    after: Option<&PageCursor>,
    limit: i64,
) -> Result<(Vec<TableCompany>, Option<PageCursor>), sqlx::Error> {
    let limit = clamp(limit);
    let spec = company_sort(&tq.sort.column).unwrap_or_else(|| company_sort("name").expect("name"));
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new(COMPANY_SELECT);
    q.push(format!(", ({})::text as sort_val", spec.expr));
    push_companies_from(&mut q, tq.sort.column == "owner");
    push_companies_where(&mut q, tq, ctx);
    if let Some(c) = after {
        push_keyset(&mut q, &spec, tq.sort.desc, c, "c.id");
    }
    push_order(&mut q, &spec, tq.sort.desc, "c.id", limit);
    let mut rows: Vec<TableCompany> = q.build_query_as().fetch_all(conn).await?;
    let next = if rows.len() as i64 > limit {
        rows.truncate(limit as usize);
        next_cursor(&tq.sort, rows.last().map(|r| (r.sort_val.clone(), r.id)))
    } else {
        None
    };
    Ok((rows, next))
}

/// The people with these ids, as the table shows them (rows the caller cannot see are absent).
/// Today uses it for the fields its own query does not carry.
pub async fn people_by_ids(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<Vec<TablePerson>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new(PERSON_SELECT);
    q.push(", null::text as sort_val");
    push_people_from(&mut q, Joins::default());
    q.push(" where p.id = any(")
        .push_bind(ids.to_vec())
        .push(")");
    q.build_query_as().fetch_all(conn).await
}

/// Every row of the query in sort order, for the export: the same page query without a limit
/// beyond `max + 1` rows.
pub async fn people_export_rows(
    conn: &mut PgConnection,
    tq: &TableQuery,
    ctx: &Ctx<'_>,
    max: i64,
) -> Result<Vec<TablePerson>, sqlx::Error> {
    let spec = person_sort(&tq.sort.column).unwrap_or_else(|| person_sort("name").expect("name"));
    let joins = people_joins(&tq.filters, Some(&tq.sort));
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new(PERSON_SELECT);
    q.push(", null::text as sort_val");
    push_people_from(&mut q, joins);
    push_people_where(&mut q, tq, ctx);
    q.push(format!(
        " order by ({}) {} nulls last, p.id asc limit ",
        spec.expr,
        if tq.sort.desc { "desc" } else { "asc" }
    ))
    .push_bind(max + 1);
    q.build_query_as().fetch_all(conn).await
}

pub async fn companies_export_rows(
    conn: &mut PgConnection,
    tq: &TableQuery,
    ctx: &Ctx<'_>,
    max: i64,
) -> Result<Vec<TableCompany>, sqlx::Error> {
    let spec = company_sort(&tq.sort.column).unwrap_or_else(|| company_sort("name").expect("name"));
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new(COMPANY_SELECT);
    q.push(", null::text as sort_val");
    push_companies_from(&mut q, tq.sort.column == "owner");
    push_companies_where(&mut q, tq, ctx);
    q.push(format!(
        " order by ({}) {} nulls last, c.id asc limit ",
        spec.expr,
        if tq.sort.desc { "desc" } else { "asc" }
    ))
    .push_bind(max + 1);
    q.build_query_as().fetch_all(conn).await
}

// ---------------------------------------------------------------------------------------------
// Counts and ids
// ---------------------------------------------------------------------------------------------

/// (total, matching): the rows the caller sees, and those after the search and the filters,
/// both under the caller's row rules.
pub async fn count_people(
    conn: &mut PgConnection,
    tq: &TableQuery,
    ctx: &Ctx<'_>,
) -> Result<(i64, i64), sqlx::Error> {
    let total: i64 = sqlx::query_scalar("select count(*) from app.sales_people")
        .fetch_one(&mut *conn)
        .await?;
    if tq.terms.is_empty() && tq.filters.is_empty() {
        return Ok((total, total));
    }
    let matching = count_matching_people(conn, tq, ctx).await?;
    Ok((total, matching))
}

pub async fn count_companies(
    conn: &mut PgConnection,
    tq: &TableQuery,
    ctx: &Ctx<'_>,
) -> Result<(i64, i64), sqlx::Error> {
    let total: i64 = sqlx::query_scalar("select count(*) from app.companies")
        .fetch_one(&mut *conn)
        .await?;
    if tq.terms.is_empty() && tq.filters.is_empty() {
        return Ok((total, total));
    }
    let matching = count_matching_companies(conn, tq, ctx).await?;
    Ok((total, matching))
}

/// How many people match (the page's `matching`; bulk's "more than 1,000").
pub async fn count_matching_people(
    conn: &mut PgConnection,
    tq: &TableQuery,
    ctx: &Ctx<'_>,
) -> Result<i64, sqlx::Error> {
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new("select count(*)");
    push_people_from(&mut q, people_joins(&tq.filters, None));
    push_people_where(&mut q, tq, ctx);
    q.build_query_scalar().fetch_one(conn).await
}

pub async fn count_matching_companies(
    conn: &mut PgConnection,
    tq: &TableQuery,
    ctx: &Ctx<'_>,
) -> Result<i64, sqlx::Error> {
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new("select count(*)");
    push_companies_from(&mut q, false);
    push_companies_where(&mut q, tq, ctx);
    q.build_query_scalar().fetch_one(conn).await
}

/// The ids of the people matching the query, in id order, at most `limit` (bulk's "all
/// matching").
pub async fn matching_person_ids(
    conn: &mut PgConnection,
    tq: &TableQuery,
    ctx: &Ctx<'_>,
    limit: i64,
) -> Result<Vec<Uuid>, sqlx::Error> {
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new("select p.id");
    push_people_from(&mut q, people_joins(&tq.filters, None));
    push_people_where(&mut q, tq, ctx);
    q.push(" order by p.id limit ").push_bind(limit);
    q.build_query_scalar().fetch_all(conn).await
}

// ---------------------------------------------------------------------------------------------
// Today
// ---------------------------------------------------------------------------------------------

/// ` and exists (select 1 from <people from> where p.id = <outer_id> and <filters>)`: the
/// filters of Today applied to a row of its own query (`outer_id` is the row's person id).
pub fn push_exists_filters(
    q: &mut QueryBuilder<'_, Postgres>,
    outer_id: &str,
    filters: &[Filter],
    ctx: &Ctx<'_>,
) {
    if filters.is_empty() {
        return;
    }
    q.push(" and exists (select 1");
    push_people_from(q, people_joins(filters, None));
    q.push(format!(" where p.id = {outer_id}"));
    for f in filters {
        push_person_filter(q, f, ctx);
    }
    q.push(")");
}

// ---------------------------------------------------------------------------------------------
// Choices (the filter pickers' options)
// ---------------------------------------------------------------------------------------------

/// One option of a choice column with how many rows have it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ChoiceCount {
    pub id: String,
    pub label: String,
    pub count: i64,
}

/// The values of a choice column among the rows the caller sees, with counts, by label; and
/// how many rows have none. `column` is one of `owner`, `booked_by`, `list`, `source`,
/// `country` (people) or `owner`, `country` (companies); `None` for any other.
pub async fn choice_counts(
    conn: &mut PgConnection,
    companies: bool,
    column: &str,
) -> Result<Option<(Vec<ChoiceCount>, i64)>, sqlx::Error> {
    let (from, key, label) = match (companies, column) {
        (false, "owner") => (
            "app.sales_people p left join app.users u on u.id = p.owner_id",
            "p.owner_id::text",
            "coalesce(u.display_name, '')",
        ),
        (false, "booked_by") => (
            "app.sales_people p left join app.users u on u.id = p.sdr_id",
            "p.sdr_id::text",
            "coalesce(u.display_name, '')",
        ),
        (false, "list") => (
            "app.sales_people p left join app.sales_lists u on u.id = p.list_id",
            "p.list_id::text",
            "coalesce(u.name, '')",
        ),
        (false, "source") => (
            "app.sales_people p",
            "nullif(btrim(p.data_source), '')",
            "nullif(btrim(p.data_source), '')",
        ),
        (false, "country") => (
            "app.sales_people p",
            "nullif(p.country::text, '')",
            "nullif(p.country::text, '')",
        ),
        (false, "market") => ("app.sales_people p", "p.market", "initcap(p.market)"),
        (true, "stage") => (
            "app.companies p",
            "case when p.client_since is null then 'prospect' else 'client' end",
            "case when p.client_since is null then 'Prospect' else 'Client' end",
        ),
        (true, "market") => (
            "(select distinct company_id, market from app.sales_people \
              where company_id is not null) p",
            "p.market",
            "initcap(p.market)",
        ),
        (true, "country") => (
            "app.companies p",
            "nullif(p.country::text, '')",
            "nullif(p.country::text, '')",
        ),
        _ => return Ok(None),
    };
    let rows: Vec<ChoiceCount> = sqlx::query_as(&format!(
        "select ({key}) as id, ({label}) as label, count(*) as count from {from} \
         where ({key}) is not null group by ({key}), ({label}) order by lower(({label})), ({key})"
    ))
    .fetch_all(&mut *conn)
    .await?;
    let none: i64 = sqlx::query_scalar(&format!(
        "select count(*) from {from} where ({key}) is null"
    ))
    .fetch_one(conn)
    .await?;
    Ok(Some((rows, none)))
}
