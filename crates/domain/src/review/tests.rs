//! Tests of the review rules (Plan 4 F1).

use super::*;
use crate::capability::{Cap, CapSet};
use crate::ids::{RoleId, StudioId, UserId};
use crate::principal::{ProjectScope, RoleGrant, Side};
use chrono::Weekday;
use serde_json::Value;
use std::collections::HashMap;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).expect("valid date")
}

// ---------------------------------------------------------------------------------------------
// Lifecycle and vocabulary
// ---------------------------------------------------------------------------------------------

const ALL_STATUSES: [CommentStatus; 9] = [
    CommentStatus::Pending,
    CommentStatus::Logged,
    CommentStatus::Open,
    CommentStatus::InProgress,
    CommentStatus::Addressed,
    CommentStatus::Verified,
    CommentStatus::Reopened,
    CommentStatus::NotChanging,
    CommentStatus::Resolved,
];
const ALL_ACTIONS: [StudioAction; 4] = [
    StudioAction::Start,
    StudioAction::NotChanging,
    StudioAction::Reopen,
    StudioAction::Resolve,
];

#[test]
fn lifecycle_table() {
    use CommentSide::{Client, Studio};
    use CommentStatus::*;
    use StudioAction as A;
    let allowed: &[(CommentSide, CommentStatus, StudioAction, CommentStatus)] = &[
        (Client, Open, A::Start, InProgress),
        (Client, Reopened, A::Start, InProgress),
        (Client, Open, A::NotChanging, NotChanging),
        (Client, InProgress, A::NotChanging, NotChanging),
        (Client, Reopened, A::NotChanging, NotChanging),
        (Client, InProgress, A::Reopen, Open),
        (Client, NotChanging, A::Reopen, Open),
        (Studio, Open, A::Resolve, Resolved),
        (Studio, Resolved, A::Reopen, Open),
    ];
    for side in [Client, Studio] {
        for from in ALL_STATUSES {
            for action in ALL_ACTIONS {
                let expected = allowed
                    .iter()
                    .find(|(s, f, a, _)| *s == side && *f == from && *a == action)
                    .map(|(_, _, _, to)| *to)
                    .ok_or("bad_transition");
                assert_eq!(
                    studio_transition(side, from, action),
                    expected,
                    "{side:?} {from:?} {action:?}"
                );
            }
        }
    }
    // The named refusals of the plan.
    assert_eq!(
        studio_transition(Client, Pending, A::Start),
        Err("bad_transition")
    );
    assert_eq!(
        studio_transition(Client, Logged, A::Start),
        Err("bad_transition")
    );
    assert_eq!(
        studio_transition(Client, Verified, A::Start),
        Err("bad_transition")
    );
    assert_eq!(
        studio_transition(Client, Open, A::Resolve),
        Err("bad_transition")
    );
}

#[test]
fn client_vocabulary_is_total() {
    use ClientStatus as C;
    use CommentStatus::*;
    let expected = [
        (Pending, Some(C::Draft)),
        (Logged, None),
        (Open, Some(C::WithStudio)),
        (InProgress, Some(C::BeingChanged)),
        (Addressed, Some(C::Changed)),
        (Verified, Some(C::Confirmed)),
        (Reopened, Some(C::Reopened)),
        (NotChanging, Some(C::NotChanging)),
        (Resolved, None),
    ];
    for (status, client) in expected {
        assert_eq!(client_status(status), client, "{status:?}");
    }
    for s in ALL_STATUSES {
        assert_eq!(CommentStatus::parse(s.as_str()), Some(s));
    }
    assert_eq!(CommentStatus::Logged.as_str(), "logged");
    assert_eq!(CommentStatus::NotChanging.as_str(), "not_changing");
}

// ---------------------------------------------------------------------------------------------
// Anchors (the shared fixture)
// ---------------------------------------------------------------------------------------------

fn fixture() -> Value {
    let text = include_str!("../../tests/fixtures/anchor_cases.json");
    serde_json::from_str(text).expect("anchor_cases.json parses")
}

/// A number of the fixture: JSON numbers, or the strings "NaN", "Infinity", "-Infinity".
fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => match s.as_str() {
            "NaN" => Some(f64::NAN),
            "Infinity" => Some(f64::INFINITY),
            "-Infinity" => Some(f64::NEG_INFINITY),
            _ => None,
        },
        _ => None,
    }
}

fn vec3(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    Some([num(&a[0])?, num(&a[1])?, num(&a[2])?])
}

struct Names(HashMap<String, RenditionId>);

impl Names {
    fn id(&mut self, name: &str) -> RenditionId {
        *self.0.entry(name.to_string()).or_default()
    }
}

fn file_facts(v: &Value, names: &mut Names) -> FileFacts {
    let kind = MediaKind::parse(v["kind"].as_str().expect("kind")).expect("media kind");
    let fps = v["fps"].as_array().map(|a| {
        Fps::new(
            a[0].as_u64().expect("num") as u32,
            a[1].as_u64().expect("den") as u32,
        )
        .expect("valid fps")
    });
    FileFacts {
        kind,
        frame_count: v["frame_count"].as_u64(),
        fps,
        glb_web: v["glb_web"]
            .as_array()
            .expect("glb_web")
            .iter()
            .map(|n| names.id(n.as_str().expect("name")))
            .collect(),
    }
}

/// The fixture's default pin with the case's overrides; `M512`/`M513` mean a mesh path of
/// that many characters.
fn pin(base: &Value, overrides: &Value, names: &mut Names) -> Pin {
    let mut p = base.as_object().expect("pin").clone();
    if let Some(o) = overrides.as_object() {
        for (k, v) in o {
            p.insert(k.clone(), v.clone());
        }
    }
    let mesh_path = match p["mesh_path"].as_str().expect("mesh_path") {
        "M512" => "m".repeat(512),
        "M513" => "m".repeat(513),
        other => other.to_string(),
    };
    Pin {
        rendition_id: names.id(p["rendition"].as_str().expect("rendition")),
        mesh_path,
        face_index: p["face_index"].as_u64().map(|f| f as u32),
        local_point: vec3(&p["local_point"]).expect("local_point"),
        normal: vec3(&p["normal"]),
        eye: vec3(&p["eye"]).expect("eye"),
        target: vec3(&p["target"]).expect("target"),
        fov: num(&p["fov"]).expect("fov"),
        render_mode: RenderMode::parse(p["render_mode"].as_str().expect("mode")).expect("mode"),
        lighting: Lighting::parse(p["lighting"].as_str().expect("lighting")).expect("lighting"),
        exposure: num(&p["exposure"]).expect("exposure"),
        approximate: p["approximate"].as_bool().expect("approximate"),
    }
}

/// The API anchor JSON as the server parses it. A `pin` kind without a `pin` object is the
/// server's `bad_pin` (the API layer answers it before `validate_anchor`).
fn anchor_input(
    a: &Value,
    base_pin: &Value,
    names: &mut Names,
) -> Result<AnchorInput, &'static str> {
    let norm = |k: &str| a.get(k).and_then(num);
    let mark = match a["kind"].as_str().expect("anchor kind") {
        "whole" => Mark::Whole,
        "point" => match (norm("x"), norm("y")) {
            (Some(x), Some(y)) => Mark::Point(Norm { x, y }),
            _ => return Err("bad_anchor"),
        },
        "rect" => match (norm("x"), norm("y"), norm("w"), norm("h")) {
            (Some(x), Some(y), Some(w), Some(h)) => Mark::Rect(NormRect { x, y, w, h }),
            _ => return Err("bad_anchor"),
        },
        "pin" => match a.get("pin") {
            Some(o) if o.is_object() => Mark::Pin(pin(base_pin, o, names)),
            _ => return Err("bad_pin"),
        },
        other => panic!("unknown anchor kind {other}"),
    };
    let range = a.get("range").and_then(Value::as_array).map(|r| {
        (
            r[0].as_u64().expect("range in"),
            r[1].as_u64().expect("range out"),
        )
    });
    // The input carries no fps at all: the server copies it from the file (assert by type:
    // this literal names every field of AnchorInput).
    Ok(AnchorInput {
        mark,
        frame: a.get("frame").and_then(Value::as_u64),
        range,
    })
}

#[test]
fn anchor_validation_table() {
    let fx = fixture();
    let mut names = Names(HashMap::new());
    let files: HashMap<String, FileFacts> = fx["files"]
        .as_object()
        .expect("files")
        .iter()
        .map(|(k, v)| (k.clone(), file_facts(v, &mut names)))
        .collect();
    let cases = fx["cases"].as_array().expect("cases");
    assert!(cases.len() >= 40, "the fixture covers the plan's cases");
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let file = &files[case["file"].as_str().expect("file")];
        let expect = case["expect"].as_str().expect("expect");
        let got = anchor_input(&case["anchor"], &fx["pin"], &mut names)
            .and_then(|input| validate_anchor(file, &input).map(|a| (input, a)));
        match got {
            Ok((input, anchor)) => {
                assert_eq!(expect, "ok", "{name}: accepted, expected {expect}");
                assert_eq!(anchor.mark, input.mark, "{name}");
                assert_eq!(anchor.frame, input.frame, "{name}");
                assert_eq!(anchor.range, input.range, "{name}");
                // The fps always comes from the file.
                assert_eq!(anchor.fps, file.fps, "{name}");
            }
            Err(code) => assert_eq!(code, expect, "{name}"),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Bodies and notes
// ---------------------------------------------------------------------------------------------

#[test]
fn body_and_note_rules() {
    assert_eq!(
        validate_body("  Make the cap darker \n"),
        Ok("Make the cap darker".into())
    );
    assert_eq!(
        validate_body("line one\nline two"),
        Ok("line one\nline two".into())
    );
    assert_eq!(validate_body("a\r\nb"), Ok("a\nb".into()));
    assert_eq!(validate_body("   \n "), Err("empty_comment"));
    assert_eq!(validate_body(""), Err("empty_comment"));
    assert_eq!(
        validate_body(&"é".repeat(MAX_BODY_CHARS)).map(|b| b.chars().count()),
        Ok(4000)
    );
    assert_eq!(
        validate_body(&"é".repeat(MAX_BODY_CHARS + 1)),
        Err("comment_too_long")
    );
    // FUZZ-4: one rule for multi-line text: tab and a bare carriage return are text, a bidi
    // override is not (FUZZ-3).
    assert_eq!(validate_body("tab\there"), Ok("tab\there".into()));
    assert_eq!(validate_body("a\rb"), Ok("a\nb".into()));
    assert_eq!(validate_body("x\u{202e}gpj"), Err("bad_characters"));
    assert_eq!(validate_body("bell\u{7}"), Err("bad_characters"));

    assert_eq!(validate_note("  Out of scope  "), Ok("Out of scope".into()));
    assert_eq!(validate_note(" "), Err("note_required"));
    assert_eq!(
        validate_note(&"x".repeat(MAX_NOTE_CHARS)).map(|n| n.len()),
        Ok(500)
    );
    assert_eq!(
        validate_note(&"x".repeat(MAX_NOTE_CHARS + 1)),
        Err("note_too_long")
    );
    assert_eq!(validate_note("nul\u{0}"), Err("bad_characters"));
    assert_eq!(MAX_DRAFTS_PER_VERSION, 500);
}

// ---------------------------------------------------------------------------------------------
// Powers
// ---------------------------------------------------------------------------------------------

fn client_with(caps: &[Cap], project: ProjectId) -> Principal {
    let grant = RoleGrant {
        role_id: RoleId::new(),
        caps: caps.iter().copied().collect::<CapSet>(),
        scope: ProjectScope::Assigned,
    };
    Principal {
        user_id: UserId::new(),
        studio_id: StudioId::new(),
        side: Side::Client,
        studio_role: None,
        memberships: HashMap::from([(project, grant)]),
        preview_of: None,
        sales_role: None,
    }
}

/// The built-in client roles' review capabilities (db::roles).
const CLIENT_LEAD: &[Cap] = &[
    Cap::ProjectView,
    Cap::VersionViewShared,
    Cap::CommentCreate,
    Cap::FeedbackSend,
    Cap::VersionApprove,
    Cap::ExtraRoundRequest,
];
const CLIENT_REVIEWER: &[Cap] = &[Cap::ProjectView, Cap::VersionViewShared, Cap::CommentCreate];

fn powers(comment: bool, send: bool, approve: bool, request_extra: bool) -> ClientPowers {
    ClientPowers {
        comment,
        send,
        approve,
        request_extra,
    }
}

#[test]
fn powers_table() {
    let p = ProjectId::new();
    let lead = client_with(CLIENT_LEAD, p);
    let reviewer = client_with(CLIENT_REVIEWER, p);
    let send_only = client_with(&[Cap::ProjectView, Cap::FeedbackSend], p);
    for mode in [SendMode::AnyMember, SendMode::ClientLeadOnly] {
        assert_eq!(
            client_powers(&lead, p, mode),
            powers(true, true, true, true),
            "lead {mode:?}"
        );
        assert_eq!(
            client_powers(&send_only, p, mode),
            powers(false, true, false, false),
            "feedback.send only {mode:?}"
        );
        // Another project: nothing.
        assert_eq!(
            client_powers(&lead, ProjectId::new(), mode),
            ClientPowers::default()
        );
    }
    // UX review 12.2: "Anyone at the client" lets the reviewer send her own comments; asking
    // for a round beyond the agreed ones stays with `extra_round.request`.
    assert_eq!(
        client_powers(&reviewer, p, SendMode::AnyMember),
        powers(true, true, false, false)
    );
    assert_eq!(
        client_powers(&reviewer, p, SendMode::ClientLeadOnly),
        powers(true, false, false, false)
    );
    let mut preview = lead.clone();
    preview.preview_of = Some(UserId::new());
    for mode in [SendMode::AnyMember, SendMode::ClientLeadOnly] {
        assert_eq!(client_powers(&preview, p, mode), ClientPowers::default());
    }
    assert_eq!(SendMode::default(), SendMode::AnyMember);
    assert_eq!(
        SendMode::parse("client_lead_only"),
        Some(SendMode::ClientLeadOnly)
    );
    assert_eq!(SendMode::parse("any_member"), Some(SendMode::AnyMember));
}

#[test]
fn studio_people_have_no_client_powers() {
    let p = ProjectId::new();
    let mut studio = client_with(CLIENT_LEAD, p);
    studio.side = Side::Studio;
    assert_eq!(
        client_powers(&studio, p, SendMode::AnyMember),
        ClientPowers::default()
    );
}

// ---------------------------------------------------------------------------------------------
// Rounds
// ---------------------------------------------------------------------------------------------

fn round(counted: bool, extra: bool) -> RoundFacts {
    RoundFacts { counted, extra }
}

#[test]
fn round_counting_table() {
    for (used, expected) in [
        (0, SendKind::Included),
        (1, SendKind::Included),
        (2, SendKind::Included),
        (3, SendKind::Extra),
        (4, SendKind::Extra),
    ] {
        assert_eq!(next_send(used, 3), expected, "used {used} of 3");
    }
    assert_eq!(
        next_send(0, 0),
        SendKind::Extra,
        "limit 0: every send is extra"
    );

    // Not counted ones are skipped; an approved extra counts, a declined one does not.
    let history = [
        round(true, false),
        round(false, false),
        round(true, true),
        round(false, true),
    ];
    assert_eq!(rounds_used(&history), 2);
    assert_eq!(rounds_used(&[]), 0);

    let p = ProjectId::new();
    let reviewer_any = client_powers(&client_with(CLIENT_REVIEWER, p), p, SendMode::AnyMember);
    assert_eq!(may_send(&reviewer_any, SendKind::Included), Ok(()));
    // UX review 12.2: an extra round is the client lead's to ask for.
    assert_eq!(
        may_send(&reviewer_any, SendKind::Extra),
        Err("extra_round_needs_lead")
    );
    let reviewer_lead_only = client_powers(
        &client_with(CLIENT_REVIEWER, p),
        p,
        SendMode::ClientLeadOnly,
    );
    assert_eq!(
        may_send(&reviewer_lead_only, SendKind::Included),
        Err("cannot_send")
    );
    assert_eq!(
        may_send(&reviewer_lead_only, SendKind::Extra),
        Err("cannot_send")
    );
    let send_only = client_powers(
        &client_with(&[Cap::ProjectView, Cap::FeedbackSend], p),
        p,
        SendMode::ClientLeadOnly,
    );
    assert_eq!(may_send(&send_only, SendKind::Included), Ok(()));
    assert_eq!(
        may_send(&send_only, SendKind::Extra),
        Err("extra_round_needs_lead")
    );
    assert_eq!(SendKind::parse("extra"), Some(SendKind::Extra));
}

// ---------------------------------------------------------------------------------------------
// Review state
// ---------------------------------------------------------------------------------------------

fn facts() -> ReviewFacts {
    ReviewFacts {
        version_shared: true,
        is_current: true,
        complete: false,
        sends_on_version: 0,
        extra_pending: false,
        archived: false,
    }
}

#[test]
fn review_state_table() {
    let base = facts();
    assert_eq!(review_state(&base), ReviewState::WithClient);
    assert_eq!(client_may_comment(&base), Ok(()));

    let not_shared = ReviewFacts {
        version_shared: false,
        ..base
    };
    assert_eq!(review_state(&not_shared), ReviewState::NotShared);
    assert_eq!(client_may_comment(&not_shared), Err("not_current_review"));

    // A second send on the same version: still with the studio, and the client may comment.
    for sends in [1, 2] {
        let sent = ReviewFacts {
            sends_on_version: sends,
            ..base
        };
        assert_eq!(review_state(&sent), ReviewState::WithStudio);
        assert_eq!(client_may_comment(&sent), Ok(()));
    }

    let extra = ReviewFacts {
        sends_on_version: 1,
        extra_pending: true,
        ..base
    };
    assert_eq!(review_state(&extra), ReviewState::ExtraPending);

    let approved = ReviewFacts {
        complete: true,
        sends_on_version: 1,
        ..base
    };
    assert_eq!(review_state(&approved), ReviewState::Approved);
    assert_eq!(client_may_comment(&approved), Err("review_approved"));

    let older = ReviewFacts {
        is_current: false,
        ..base
    };
    assert_eq!(client_may_comment(&older), Err("not_current_review"));

    let archived = ReviewFacts {
        archived: true,
        ..approved
    };
    assert_eq!(client_may_comment(&archived), Err("project_archived"));
    assert_eq!(review_state(&archived), ReviewState::Approved);
}

#[test]
fn studio_may_log_follows_client_rule() {
    let base = facts();
    let cases = [
        base,
        ReviewFacts {
            version_shared: false,
            ..base
        },
        ReviewFacts {
            is_current: false,
            ..base
        },
        ReviewFacts {
            complete: true,
            ..base
        },
        ReviewFacts {
            archived: true,
            ..base
        },
        ReviewFacts {
            sends_on_version: 2,
            extra_pending: true,
            ..base
        },
    ];
    for f in cases {
        assert_eq!(studio_may_log(&f), client_may_comment(&f), "{f:?}");
    }
    assert_eq!(
        studio_may_log(&ReviewFacts {
            complete: true,
            ..base
        }),
        Err("review_approved")
    );
}

#[test]
fn review_complete_with_carry_over() {
    let (s1, s2) = (SlotId::new(), SlotId::new());
    let (f1, f2, f2b) = (FileId::new(), FileId::new(), FileId::new());
    // Version 1 approved both items.
    let approved: HashSet<(SlotId, FileId)> = [(s1, f1), (s2, f2)].into_iter().collect();
    // Version 2 carries both files over: still complete.
    assert!(review_complete(&[(s1, f1), (s2, f2)], &approved));
    // Version 3 replaced the file of slot 2: not complete until it is approved.
    assert!(!review_complete(&[(s1, f1), (s2, f2b)], &approved));
    let mut more = approved.clone();
    more.insert((s2, f2b));
    assert!(review_complete(&[(s1, f1), (s2, f2b)], &more));
    // An empty version is never complete.
    assert!(!review_complete(&[], &approved));
}

// ---------------------------------------------------------------------------------------------
// Automatic status
// ---------------------------------------------------------------------------------------------

#[test]
fn review_status_table() {
    use MilestoneKind::{Delivery, Internal, Review};
    use ReviewEvent::{Completed, Reopened, Shared};
    use WorkStatus::{Done, InProgress, NotStarted};
    let expected = [
        (NotStarted, Shared, Some(InProgress)),
        (InProgress, Shared, None),
        (Done, Shared, None),
        (NotStarted, Completed, Some(Done)),
        (InProgress, Completed, Some(Done)),
        (Done, Completed, None),
        (NotStarted, Reopened, None),
        (InProgress, Reopened, None),
        (Done, Reopened, Some(InProgress)),
    ];
    for (current, event, to) in expected {
        assert_eq!(
            review_status(Review, current, event),
            to,
            "{current:?} {event:?}"
        );
        for other in [Internal, Delivery] {
            assert_eq!(review_status(other, current, event), None, "{other:?}");
        }
    }
    assert_eq!(
        manual_status_allowed(Review),
        Err("review_status_automatic")
    );
    assert_eq!(manual_status_allowed(Internal), Ok(()));
    assert_eq!(manual_status_allowed(Delivery), Ok(()));
}

/// SPEC-1 / DATA-1: the Delivery milestone is Done only by a release: no manual Done, no
/// manual move out of Done, and the task roll-up never finishes (or un-finishes) it.
#[test]
fn delivery_done_only_by_release() {
    use MilestoneKind::*;
    use WorkStatus::*;
    for (from, to, ok) in [
        (NotStarted, InProgress, true),
        (InProgress, NotStarted, true),
        (InProgress, Done, false),
        (NotStarted, Done, false),
        (Done, InProgress, false),
        (Done, NotStarted, false),
    ] {
        let want = if ok {
            Ok(())
        } else {
            Err("delivery_by_release")
        };
        assert_eq!(
            manual_status_change(Delivery, from, to),
            want,
            "{from:?} -> {to:?}"
        );
        assert_eq!(
            manual_status_change(Internal, from, to),
            Ok(()),
            "{from:?} -> {to:?}"
        );
    }
    assert_eq!(
        manual_status_change(Review, InProgress, Done),
        Err("review_status_automatic")
    );
    // Roll-up: (current, done, started, total) -> new status (None: left as it is).
    assert_eq!(rolled_up_status(Internal, InProgress, 2, 2, 2), Some(Done));
    assert_eq!(
        rolled_up_status(Delivery, InProgress, 2, 2, 2),
        Some(InProgress)
    );
    assert_eq!(
        rolled_up_status(Delivery, NotStarted, 2, 2, 2),
        Some(InProgress)
    );
    assert_eq!(rolled_up_status(Delivery, Done, 1, 2, 2), None);
    assert_eq!(
        rolled_up_status(Delivery, NotStarted, 0, 2, 0),
        Some(NotStarted)
    );
    assert_eq!(rolled_up_status(Review, NotStarted, 2, 2, 2), None);
    assert_eq!(rolled_up_status(Internal, Done, 0, 0, 0), None);
}

#[test]
fn feedback_due_table() {
    let mon_sat = [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
    ];
    let monday_holiday = d(2026, 12, 7);
    let working = |day: NaiveDate| {
        crate::planning::is_working_day(day, &mon_sat, &[monday_holiday, d(2026, 12, 25)])
    };
    // Shared before the due date: the due date.
    assert_eq!(
        feedback_due(d(2026, 12, 4), d(2026, 12, 1), working),
        d(2026, 12, 4)
    );
    // Shared the day before the due date: the due date (the next working day is the same day).
    assert_eq!(
        feedback_due(d(2026, 12, 3), d(2026, 12, 2), working),
        d(2026, 12, 3)
    );
    // Shared on the due date or later: the next working day.
    assert_eq!(
        feedback_due(d(2026, 12, 2), d(2026, 12, 2), working),
        d(2026, 12, 3)
    );
    assert_eq!(
        feedback_due(d(2026, 11, 20), d(2026, 12, 2), working),
        d(2026, 12, 3)
    );
    // A share on Saturday before a Monday holiday: Tuesday.
    assert_eq!(
        feedback_due(d(2026, 12, 1), d(2026, 12, 5), working),
        d(2026, 12, 8)
    );
    // Thursday 24 Dec, Friday 25 Dec a holiday: Saturday 26 Dec.
    assert_eq!(
        feedback_due(d(2026, 12, 1), d(2026, 12, 24), working),
        d(2026, 12, 26)
    );
    // A calendar with no working day at all still answers (the next calendar day).
    assert_eq!(
        feedback_due(d(2026, 12, 1), d(2026, 12, 5), |_| false),
        d(2026, 12, 6)
    );
}

#[test]
fn delay_note_wording() {
    assert_eq!(
        delay_note(d(2026, 12, 2), d(2026, 12, 4)).as_deref(),
        Some("Feedback was due Wed 2 Dec and arrived Fri 4 Dec, 2 days late")
    );
    assert_eq!(
        delay_note(d(2026, 12, 1), d(2026, 12, 2)).as_deref(),
        Some("Feedback was due Tue 1 Dec and arrived Wed 2 Dec, 1 day late")
    );
    assert_eq!(delay_note(d(2026, 12, 2), d(2026, 12, 2)), None);
    assert_eq!(delay_note(d(2026, 12, 2), d(2026, 11, 30)), None);
}

#[test]
fn release_gate_table() {
    let review = |complete| FinalReview {
        milestone: MilestoneId::new(),
        version: VersionId::new(),
        complete,
    };
    // No override parameter exists (assert by type: the literal names every field).
    assert_eq!(
        release_gate(&ReleaseFacts {
            final_review: Some(review(true))
        }),
        Ok(())
    );
    assert_eq!(
        release_gate(&ReleaseFacts {
            final_review: Some(review(false))
        }),
        Err("not_approved")
    );
    assert_eq!(
        release_gate(&ReleaseFacts { final_review: None }),
        Err("no_final_review")
    );
}

#[test]
fn conflict_pair_orders_and_refuses_same() {
    let (a, b) = (CommentId::new(), CommentId::new());
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    assert_eq!(conflict_pair(a, b), Ok((lo, hi)));
    assert_eq!(conflict_pair(b, a), Ok((lo, hi)));
    assert_eq!(conflict_pair(a, a), Err("same_comment"));
}

#[test]
fn text_enums_round_trip() {
    for k in [
        AnchorKind::Whole,
        AnchorKind::Point,
        AnchorKind::Rect,
        AnchorKind::Pin,
    ] {
        assert_eq!(AnchorKind::parse(k.as_str()), Some(k));
    }
    for a in ALL_ACTIONS {
        assert_eq!(StudioAction::parse(a.as_str()), Some(a));
    }
    for s in [
        ReviewState::NotShared,
        ReviewState::WithClient,
        ReviewState::WithStudio,
        ReviewState::ExtraPending,
        ReviewState::Approved,
    ] {
        assert_eq!(ReviewState::parse(s.as_str()), Some(s));
    }
    assert_eq!(CommentSide::parse("studio"), Some(CommentSide::Studio));
    assert_eq!(Lighting::parse("softbox"), Some(Lighting::Softbox));
    assert_eq!(RenderMode::parse("wireframe"), Some(RenderMode::Wireframe));
    assert_eq!(
        Mark::Rect(NormRect {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0
        })
        .kind(),
        AnchorKind::Rect
    );
}

/// CLIENT-8 (ruling): while an extra round waits for the studio, no further round is sent.
#[test]
fn no_round_while_extra_round_waits() {
    let mut f = ReviewFacts {
        version_shared: true,
        is_current: true,
        complete: false,
        sends_on_version: 1,
        extra_pending: true,
        archived: false,
    };
    assert_eq!(may_send_round(&f), Err("extra_round_waiting"));
    f.extra_pending = false;
    assert_eq!(may_send_round(&f), Ok(()));
}

// ---------------------------------------------------------------------------------------------
// Rounds per step (0125, owner decision 18 Dec 2026)
// ---------------------------------------------------------------------------------------------

#[test]
fn round_mode_counts_rounds_on_the_project_or_on_the_step() {
    let (look, hero) = (MilestoneId::new(), MilestoneId::new());
    assert_eq!(RoundMode::default(), RoundMode::Project);
    assert!(RoundMode::Project.counts_on(look, hero));
    assert!(RoundMode::Project.counts_on(look, look));
    assert!(RoundMode::Milestone.counts_on(look, look));
    assert!(!RoundMode::Milestone.counts_on(look, hero));

    // Two rounds on Look use up Look's 2, and Hero film's are still all there.
    let steps = [look, look];
    let used_on = |step| {
        steps
            .iter()
            .filter(|s| RoundMode::Milestone.counts_on(**s, step))
            .count() as u32
    };
    assert_eq!(next_send(used_on(look), 2), SendKind::Extra);
    assert_eq!(next_send(used_on(hero), 2), SendKind::Included);
    // Shared across the project, the same two rounds use up all 2.
    let shared = steps
        .iter()
        .filter(|s| RoundMode::Project.counts_on(**s, hero))
        .count() as u32;
    assert_eq!(next_send(shared, 2), SendKind::Extra);

    assert_eq!(RoundMode::parse("milestone"), Some(RoundMode::Milestone));
    assert_eq!(RoundMode::parse("step"), None);
    assert_eq!(RoundMode::Project.as_str(), "project");
}

#[test]
fn the_round_mode_is_fixed_once_a_round_exists() {
    assert_eq!(may_change_round_mode(0), Ok(()));
    assert_eq!(may_change_round_mode(1), Err("round_mode_locked"));
}
