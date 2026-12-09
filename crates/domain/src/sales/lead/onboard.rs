//! Onboarding a sales company as a portal client (design §11): what the request must hold and
//! the words it leaves behind.

use serde::Deserialize;
use uuid::Uuid;

/// The longest project name (the portal's own limit).
pub const PROJECT_NAME_MAX: usize = 120;
/// The contacts line holds at most this many characters (a short line, as a studio note is).
pub const NOTE_MAX: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
pub struct OnboardRequest {
    pub company_id: Uuid,
    pub project_name: String,
    pub contact_person_ids: Vec<Uuid>,
    /// Reuse this portal client instead of making one.
    #[serde(default)]
    pub use_client_company_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub company_id: Uuid,
    pub project_name: String,
    pub contacts: Vec<Uuid>,
    pub use_client_company_id: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum OnboardError {
    #[error("invalid_project_name")]
    ProjectName,
    #[error("contact_needed")]
    ContactNeeded,
}

impl OnboardError {
    pub fn code(self) -> &'static str {
        match self {
            OnboardError::ProjectName => "invalid_project_name",
            OnboardError::ContactNeeded => "contact_needed",
        }
    }
}

/// The request with the name trimmed and the contacts without repeats (order kept).
pub fn check(req: &OnboardRequest) -> Result<Checked, OnboardError> {
    let name = req.project_name.trim();
    if name.is_empty()
        || name.chars().count() > PROJECT_NAME_MAX
        || crate::text::has_hidden_or_control(name)
    {
        return Err(OnboardError::ProjectName);
    }
    let mut contacts: Vec<Uuid> = Vec::new();
    for id in &req.contact_person_ids {
        if !contacts.contains(id) {
            contacts.push(*id);
        }
    }
    if contacts.is_empty() {
        return Err(OnboardError::ContactNeeded);
    }
    Ok(Checked {
        company_id: req.company_id,
        project_name: name.to_string(),
        contacts,
        use_client_company_id: req.use_client_company_id,
    })
}

/// A client contact as the studio will need it to send an invitation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
}

/// The line "Client contacts from sales: …" for the studio's notice (never the project's studio
/// note, which is the client's to read: QA I5), at most [`NOTE_MAX`] characters. Names and
/// emails come first; phones follow while they fit; a contact that does not fit is dropped
/// whole and the note ends "and N more".
pub fn contacts_note(contacts: &[Contact]) -> String {
    const HEAD: &str = "Client contacts from sales: ";
    let render = |c: &Contact, phone: bool| {
        let mut parts = vec![c.name.trim().to_string()];
        if let Some(e) = c.email.as_deref().filter(|e| !e.trim().is_empty()) {
            parts.push(e.trim().to_string());
        }
        if phone && let Some(p) = c.phone.as_deref().filter(|p| !p.trim().is_empty()) {
            parts.push(p.trim().to_string());
        }
        parts.join(", ")
    };
    let fits = |text: &str| text.chars().count() <= NOTE_MAX;
    for with_phone in [true, false] {
        let all = format!(
            "{HEAD}{}",
            contacts
                .iter()
                .map(|c| render(c, with_phone))
                .collect::<Vec<_>>()
                .join("; ")
        );
        if fits(&all) {
            return all;
        }
    }
    let mut kept: Vec<String> = Vec::new();
    for (i, c) in contacts.iter().enumerate() {
        let mut next = kept.clone();
        next.push(render(c, false));
        let left = contacts.len() - i - 1;
        let tail = if left > 0 {
            format!(" and {left} more")
        } else {
            String::new()
        };
        if !fits(&format!("{HEAD}{}{tail}", next.join("; "))) {
            break;
        }
        kept = next;
    }
    let left = contacts.len() - kept.len();
    let tail = if left > 0 {
        format!(" and {left} more")
    } else {
        String::new()
    };
    let text = format!("{HEAD}{}{tail}", kept.join("; "));
    // Even one contact may be too long (a very long name): cut it.
    text.chars().take(NOTE_MAX).collect()
}

/// The timeline line of one contact.
pub fn timeline_summary(project_name: &str) -> String {
    format!("Onboarded. Project: {project_name}")
}

/// The notice for the studio's Admins and Leads: title, and the contacts as its body. Only the
/// studio reads it; the contacts are for the invitation they send later (design §11).
pub fn notice_text(company: &str, contacts: &[Contact]) -> (String, String) {
    (
        format!("Sales onboarded {company}. Set up the project."),
        contacts_note(contacts),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(name: &str, contacts: Vec<Uuid>) -> OnboardRequest {
        OnboardRequest {
            company_id: Uuid::nil(),
            project_name: name.into(),
            contact_person_ids: contacts,
            use_client_company_id: None,
        }
    }

    #[test]
    fn project_name_is_required_and_trimmed() {
        let one = vec![Uuid::from_u128(1)];
        assert_eq!(
            check(&req("  ", one.clone())),
            Err(OnboardError::ProjectName)
        );
        assert_eq!(
            check(&req(&"x".repeat(121), one.clone())),
            Err(OnboardError::ProjectName)
        );
        assert_eq!(
            check(&req("  Launch film ", one)).unwrap().project_name,
            "Launch film"
        );
    }

    #[test]
    fn at_least_one_contact() {
        assert_eq!(
            check(&req("Film", vec![])),
            Err(OnboardError::ContactNeeded)
        );
        let a = Uuid::from_u128(1);
        assert_eq!(check(&req("Film", vec![a, a])).unwrap().contacts, vec![a]);
    }

    #[test]
    fn the_note_names_the_contacts_and_stays_short() {
        let c = |n: &str| Contact {
            name: n.into(),
            email: Some(format!("{n}@brightleaf.example")),
            phone: Some("+919800000001".into()),
        };
        let note = contacts_note(&[c("Anu"), c("Bela")]);
        assert!(note.starts_with(
            "Client contacts from sales: Anu, Anu@brightleaf.example, +919800000001; Bela"
        ));
        let many: Vec<Contact> = (0..12).map(|i| c(&format!("Person{i}"))).collect();
        let note = contacts_note(&many);
        assert!(note.chars().count() <= NOTE_MAX, "{note}");
        assert!(note.contains(" more"), "{note}");
        assert!(note.contains("Person0"));
    }

    #[test]
    fn the_notice_carries_the_contacts() {
        let anu = Contact {
            name: "Anu".into(),
            email: None,
            phone: Some("+919800000001".into()),
        };
        let (title, body) = notice_text("Brightleaf", &[anu]);
        assert_eq!(title, "Sales onboarded Brightleaf. Set up the project.");
        assert_eq!(body, "Client contacts from sales: Anu, +919800000001");
    }
}
