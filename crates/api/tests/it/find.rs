//! Find (UI redesign, task A2): `GET /api/find?q=`. One request answers what the asking person
//! could open on each page by themselves: projects as their Projects list, client companies only
//! for those who open Clients (`project.create`, ruling R13), sales companies and people by the
//! sales row rules, studio people only for `users.manage`. Clients get 404.
//!
//! `cargo test -p api --test it find`

use axum::http::{Method, StatusCode, header};
use axum::{body::Body, http::Request};
use db::sales::testing::{self as fx, SalesWorld};
use db::testing::MemberStatus;
use domain::ids::UserId;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

/// The sales world (Asha Admin, Lata Lead, Ravi Rep, Rina Rep, Arun "Artist (limited)") in the
/// harness's studio.
async fn sales_world(h: &Harness) -> SalesWorld {
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::world_in(&h.studio, &mut c, h.roles).await.unwrap()
}

async fn find_as(h: &Harness, who: UserId, q: &str) -> (StatusCode, Value) {
    let s = h.session_for(who).await;
    let res = h
        .call(Method::GET, &format!("/api/find?q={q}"), Some(&s), None)
        .await;
    let status = res.status();
    (status, body_json(res).await)
}

/// `GET /api/find?q=` as `who`; must answer 200.
async fn find(h: &Harness, who: UserId, q: &str) -> Value {
    let (st, v) = find_as(h, who, q).await;
    assert_eq!(st, StatusCode::OK, "{q}: {v}");
    v
}

fn names(v: &Value, group: &str) -> Vec<String> {
    v[group]
        .as_array()
        .unwrap_or_else(|| panic!("no {group}: {v}"))
        .iter()
        .map(|i| i["name"].as_str().unwrap().to_string())
        .collect()
}

fn kinds(v: &Value) -> Vec<(String, String)> {
    v["companies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["name"].as_str().unwrap().to_string(),
                i["kind"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn pair(name: &str, kind: &str) -> (String, String) {
    (name.to_string(), kind.to_string())
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn find_answers_only_what_the_asker_could_open(pool: PgPool) {
    let h = harness(pool).await;
    let w = sales_world(&h).await;
    // "anita": rep A's lead.
    let mut c = h.db.admin.acquire().await.unwrap();
    let brightleaf = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    fx::person(
        &mut c,
        brightleaf,
        "Anita Rao",
        "UNKNOWN",
        Some("+919811100001"),
    )
    .await
    .unwrap();
    // "kestrel": a client with two projects, and rep A's prospect of the same name.
    fx::company(&mut c, w.studio, Some(w.rep_a), "Kestrel Films")
        .await
        .unwrap();
    drop(c);
    let kestrel = h.studio.client_company("Kestrel Films").await.unwrap();
    let alpha = h
        .studio
        .project(kestrel, "KES-1", "Kestrel Alpha")
        .await
        .unwrap();
    h.studio
        .project(kestrel, "KES-2", "Kestrel Beta")
        .await
        .unwrap();
    let riya = h
        .studio
        .client(kestrel, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(alpha, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    // R11: the staff Artist is the built-in Artist, on Kestrel Alpha only.
    let artist = h
        .studio
        .staff("Mia Artist", "mia@xperie.nz", builtin_artist(&h).await)
        .await
        .unwrap();
    h.studio.assign(alpha, artist).await.unwrap();
    let lena = h
        .studio
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let fay = h
        .studio
        .freelancer(
            "Fay Freelancer",
            "fay@xperie.nz",
            h.roles.freelancer,
            chrono::NaiveDate::from_ymd_opt(2099, 1, 1).unwrap(),
        )
        .await
        .unwrap();
    h.studio.assign(alpha, fay).await.unwrap();

    // "anita": rep A -> 1 person; rep B -> 0; the sales lead -> 1; an Artist -> no people and no
    // sales company.
    let a = find(&h, w.rep_a, "anita").await;
    assert_eq!(names(&a, "people"), ["Anita Rao"]);
    let anita = &a["people"][0];
    assert_eq!(anita["company"], "Brightleaf");
    // The status by its name, never its key (0091 names the first status "New lead").
    assert_eq!(anita["status_label"], "New lead");
    let mut keys: Vec<&str> = anita
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["company", "id", "name", "status_label"]);
    assert!(names(&find(&h, w.rep_b, "anita").await, "people").is_empty());
    assert_eq!(
        names(&find(&h, w.lead, "anita").await, "people"),
        ["Anita Rao"]
    );
    let art = find(&h, artist, "anita").await;
    assert_eq!(art["people"], json!([]));
    assert!(kinds(&art).iter().all(|(_, k)| k != "sales"), "{art}");
    // By company name, under the same rules.
    assert_eq!(
        names(&find(&h, w.rep_a, "brightleaf").await, "people"),
        ["Anita Rao"]
    );
    assert!(names(&find(&h, w.rep_b, "brightleaf").await, "people").is_empty());

    // "kestrel": the Lead Artist -> the client company and its projects.
    let l = find(&h, lena, "kestrel").await;
    assert_eq!(kinds(&l), [pair("Kestrel Films", "client")]);
    assert_eq!(l["companies"][0]["id"], json!(kestrel.to_string()));
    assert_eq!(names(&l, "projects"), ["Kestrel Alpha", "Kestrel Beta"]);
    assert_eq!(l["projects"][0]["code"], "KES-1");
    assert_eq!(l["projects"][0]["company"], "Kestrel Films");
    assert_eq!(l["projects"][0]["id"], json!(alpha.to_string()));
    assert_eq!(l["people"], json!([]));
    assert_eq!(l["staff"], json!([]));
    // Rep A -> the company by name only, as the sales company it is; never the client or its
    // projects.
    // One company record (0097): a rep sees every client's name, as every studio person does,
    // and the prospect they work; never the client's projects.
    let r = find(&h, w.rep_a, "kestrel").await;
    let mut rk = kinds(&r);
    rk.sort();
    assert_eq!(
        rk,
        [
            pair("Kestrel Films", "client"),
            pair("Kestrel Films", "sales")
        ]
    );
    assert_eq!(r["projects"], json!([]));
    // Rep B does not see rep A's prospect; the client, yes.
    assert_eq!(
        kinds(&find(&h, w.rep_b, "kestrel").await),
        [pair("Kestrel Films", "client")]
    );
    // The Admin opens both pages: both companies.
    let ad = find(&h, w.admin, "kestrel").await;
    let mut both = kinds(&ad);
    both.sort();
    assert_eq!(
        both,
        [
            pair("Kestrel Films", "client"),
            pair("Kestrel Films", "sales")
        ]
    );
    // A project the Artist is not on is not in the Artist's projects (the Artist opens Clients:
    // the client company is there).
    let art = find(&h, artist, "kestrel").await;
    assert_eq!(names(&art, "projects"), ["Kestrel Alpha"]);
    assert_eq!(kinds(&art), [pair("Kestrel Films", "client")]);
    // A Freelancer: no client company, no project they are not on.
    let f = find(&h, fay, "kestrel").await;
    assert_eq!(names(&f, "projects"), ["Kestrel Alpha"]);
    assert_eq!(f["companies"], json!([]));
    assert_eq!(f["people"], json!([]));
    assert_eq!(f["staff"], json!([]));

    // Staff: the Admin searching "ravi" -> 1; a rep searching "ravi" -> [].
    let s = find(&h, w.admin, "ravi").await;
    assert_eq!(names(&s, "staff"), ["Ravi Rep"]);
    assert_eq!(s["staff"][0]["role"], "Sales rep");
    assert_eq!(s["staff"][0]["id"], json!(w.rep_a.to_string()));
    assert_eq!(find(&h, w.rep_a, "ravi").await["staff"], json!([]));
    assert_eq!(find(&h, lena, "ravi").await["staff"], json!([]));
    // By email, with the role's name.
    let m = find(&h, w.admin, "mia@").await;
    assert_eq!(names(&m, "staff"), ["Mia Artist"]);
    assert_eq!(m["staff"][0]["role"], "Artist");
    // A client is not studio staff.
    assert!(names(&find(&h, w.admin, "riya").await, "staff").is_empty());
    // R39: not by the studio's domain, which every colleague's email shares.
    assert!(names(&find(&h, w.admin, "xperie").await, "staff").is_empty());

    // Clients get 404.
    let s = h.session_for(riya).await;
    assert_eq!(
        h.call(Method::GET, "/api/find?q=anita", Some(&s), None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call(Method::GET, "/api/find?q=kestrel", Some(&s), None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    // Signed out: 401.
    assert_eq!(
        h.call(Method::GET, "/api/find?q=anita", None, None)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn find_ranks_and_limits(pool: PgPool) {
    let h = harness(pool).await;
    let w = sales_world(&h).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let acme = fx::company(&mut c, w.studio, Some(w.rep_a), "Acme")
        .await
        .unwrap();
    // Seven people with "arun" in their name: two start with it.
    for n in [
        "Varun Mehta",
        "Arun Das",
        "Tarun Iyer",
        "Arun Bose",
        "Varun Sen",
        "Varun Rao",
        "Karuna Shah",
    ] {
        fx::person(&mut c, acme, n, "NR", None).await.unwrap();
    }
    fx::person(&mut c, acme, "Anita Rao", "NR", Some("+919876543210"))
        .await
        .unwrap();
    fx::person(&mut c, acme, "Bala", "NR", Some("+919811100002"))
        .await
        .unwrap();
    drop(c);

    // At most five; a name that starts with the text before one that contains it, then by name.
    let v = find(&h, w.rep_a, "arun").await;
    let got = names(&v, "people");
    assert_eq!(
        got,
        [
            "Arun Bose",
            "Arun Das",
            "Karuna Shah",
            "Tarun Iyer",
            "Varun Mehta"
        ]
    );
    let pos = |n: &str| got.iter().position(|g| g == n).unwrap();
    assert!(pos("Arun Das") < pos("Varun Mehta"));
    // None starts with "run": the first five by name.
    assert_eq!(
        names(&find(&h, w.rep_a, "run").await, "people"),
        [
            "Arun Bose",
            "Arun Das",
            "Karuna Shah",
            "Tarun Iyer",
            "Varun Mehta"
        ]
    );

    // Under two characters: every group empty.
    let empty = json!({ "projects": [], "companies": [], "people": [], "staff": [] });
    for q in ["a", "", "%20%20a%20%20"] {
        assert_eq!(find(&h, w.admin, q).await, empty, "{q:?}");
    }
    let s = h.session_for(w.admin).await;
    assert_eq!(
        body_json(h.call(Method::GET, "/api/find", Some(&s), None).await).await,
        empty
    );
    // Over 80 characters: 422; 80 is fine.
    let (st, _) = find_as(&h, w.admin, &"a".repeat(81)).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    let (st, _) = find_as(&h, w.admin, &"a".repeat(80)).await;
    assert_eq!(st, StatusCode::OK);
    // Trimmed and any letter case.
    let lead_a = find(&h, w.lead, "anita").await;
    assert_eq!(names(&lead_a, "people"), ["Anita Rao"]);
    assert_eq!(find(&h, w.lead, "%20%20ANITA%20%20").await, lead_a);
    // Digits find the person whose number holds them.
    let v = find(&h, w.lead, "98765").await;
    assert_eq!(names(&v, "people"), ["Anita Rao"]);
    assert_eq!(
        names(&find(&h, w.lead, "%2B91%2098765").await, "people"),
        ["Anita Rao"]
    );
    // A LIKE wildcard is a plain character.
    assert_eq!(find(&h, w.lead, "a%25a").await["people"], json!([]));
    assert_eq!(find(&h, w.lead, "a_a").await["people"], json!([]));
}

/// An Admin previewing a role reads Find with that role's rights alone, read-only (the database
/// context is the Admin's own: every group is also gated in code).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_role_preview_finds_only_what_the_role_opens(pool: PgPool) {
    let h = harness(pool).await;
    let w = sales_world(&h).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Kestrel Films")
        .await
        .unwrap();
    fx::person(&mut c, co, "Kestrel Person", "NR", None)
        .await
        .unwrap();
    drop(c);
    let kestrel = h.studio.client_company("Kestrel Films").await.unwrap();
    h.studio
        .project(kestrel, "KES-1", "Kestrel Alpha")
        .await
        .unwrap();
    let asha = h.session_for(w.admin).await;
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/admin/preview/role/{}", h.roles.lead))
        .header(header::COOKIE, format!("xp_session={asha}"))
        .body(Body::empty())
        .unwrap();
    let res = h.send(req).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let token = cookie_value(&cookies, "xp_session").unwrap();
    let admin = cookie_value(&cookies, "xp_session_admin").unwrap();
    let cookie = format!("xp_session={token}; xp_session_admin={admin}");
    let get = |uri: &'static str| {
        let req = Request::builder()
            .method(Method::GET)
            .uri(uri)
            .header(header::COOKIE, cookie.clone())
            .body(Body::empty())
            .unwrap();
        h.send(req)
    };
    let res = get("/api/find?q=kestrel").await;
    assert_eq!(res.status(), StatusCode::OK);
    let v = body_json(res).await;
    // Lead Artist: the projects; no sales, no staff. No client company either: a preview is
    // read-only and `project.create` is a write right, so the Clients list itself answers 404
    // in a preview.
    assert_eq!(names(&v, "projects"), ["Kestrel Alpha"]);
    assert_eq!(v["companies"], json!([]));
    assert_eq!(get("/api/companies").await.status(), StatusCode::NOT_FOUND);
    assert_eq!(v["people"], json!([]));
    let v = body_json(get("/api/find?q=asha").await).await;
    assert_eq!(v["staff"], json!([]));
}

/// Control characters are not searched: a text that has under two characters left once they are
/// dropped answers every group empty (it would otherwise match everything).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn control_characters_do_not_count_toward_the_two_character_floor(pool: PgPool) {
    let h = harness(pool).await;
    let w = sales_world(&h).await;
    let kestrel = h.studio.client_company("Kestrel Films").await.unwrap();
    h.studio
        .project(kestrel, "KES-1", "Kestrel Alpha")
        .await
        .unwrap();
    let empty = json!({"projects": [], "companies": [], "people": [], "staff": []});
    // C1 controls (U+0080..U+009F) get past the request filter, which refuses C0 ones with 422.
    for q in [
        "%C2%80%C2%80",
        "a%C2%80",
        "%C2%80%C2%9F%C2%80",
        "%C2%80a%C2%85",
    ] {
        assert_eq!(find(&h, w.admin, q).await, empty, "{q}");
    }
    assert_eq!(
        find_as(&h, w.admin, "%01%01").await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    // Two real characters around a control character still search.
    let v = find(&h, w.admin, "ke%C2%80st").await;
    assert_eq!(names(&v, "projects"), ["Kestrel Alpha"]);
}

/// A preview of a person reads with the Admin's row rules, then each project is checked with the
/// person's own rights: a group is not left short while more of their projects match.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn projects_group_fills_from_the_persons_own_projects(pool: PgPool) {
    let h = harness(pool).await;
    let w = sales_world(&h).await;
    let kestrel = h.studio.client_company("Kestrel Films").await.unwrap();
    for i in 1..=7 {
        h.studio
            .project(kestrel, &format!("KES-{i}"), &format!("Kestrel A{i}"))
            .await
            .unwrap();
    }
    let zed = h
        .studio
        .project(kestrel, "KES-Z", "Kestrel Zed")
        .await
        .unwrap();
    let mia = h
        .studio
        .staff("Mia Artist", "mia@xperie.nz", builtin_artist(&h).await)
        .await
        .unwrap();
    h.studio.assign(zed, mia).await.unwrap();
    let asha = h.session_for(w.admin).await;
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/admin/preview/{mia}"))
        .header(header::COOKIE, format!("xp_session={asha}"))
        .body(Body::empty())
        .unwrap();
    let res = h.send(req).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let cookie = format!(
        "xp_session={}; xp_session_admin={}",
        cookie_value(&cookies, "xp_session").unwrap(),
        cookie_value(&cookies, "xp_session_admin").unwrap()
    );
    let req = Request::builder()
        .method(Method::GET)
        .uri("/api/find?q=kestrel")
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    let v = body_json(h.send(req).await).await;
    assert_eq!(names(&v, "projects"), ["Kestrel Zed"]);
}
