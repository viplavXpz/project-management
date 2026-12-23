# Xperienz studio portal

Where a CGI studio plans and delivers client projects, and where its sales team works its leads.
The words people read on screen are listed in `docs/glossary.md`; this file says what the things are.

## Companies

**Company**:
A business the studio sells to or works for. Its stage is prospect or client.
_Avoid_: Account, client (as the name of the record)

**Prospect**:
A company's stage before it has any project.

**Client**:
A company's stage from the moment its first project is created, and only then.
_Avoid_: Won (a lead reaching CO does not by itself make its company a client)

## Studio

**Milestone**:
A planned step of a project; its kind is internal, review or delivery.
_Avoid_: Step, job

**Review milestone**:
A milestone where the client gives feedback on what the studio shares.
_Avoid_: Review step

**Review round**:
One send of feedback by the client. A project counts its rounds across the whole project, or on each review milestone.
_Avoid_: Feedback round (that is only the client's word)

**Draft**:
A plan that has not been sent to the client, or was changed since it was sent.

**Project draft**:
A new project the AI helper has filled in but nobody has created yet.
_Avoid_: Draft (that is a plan's state)

## Sales

**Lead**:
A person at a company that the sales team is trying to win.
_Avoid_: Contact, person, prospect (a prospect is a company)

**KDM**:
The key decision maker at a company: the person a lead should ideally be.

**Rep**:
Anyone who holds leads, whatever their role, an Admin included.
_Avoid_: Owner

**Sales manager**:
The role that runs the reps: shares out leads and sees everyone's.
_Avoid_: Sales lead (a lead is a person being sold to)

**Next action**:
What a person decided happens next with a lead: the day, and maybe the time, by call, email or WhatsApp, and what we are waiting for.
_Avoid_: Follow-up (a follow-up is a message), retry

**Retry**:
The day the system says to try a lead again after no answer. Nobody promised it.
_Avoid_: Next action

### Lead statuses

Each lead has one status, shown by its code. These are the studio's own codes (owner, 22 Dec 2026).

**CB, Call Back**:
The lead asked to be called again.

**MB, Mail Brochure**:
The lead asked for the brochure by email.
_Avoid_: Meeting booked

**MS, Meeting Scheduled**:
A meeting with the lead is set for a day and time.

**DC, Discovery Call done**:
The first proper conversation about the lead's needs has happened.

**CO, Company Onboarded**:
The lead's company has come on board as a client.
_Avoid_: Converted, won

**FP, Future Prospect**:
Interested, but not now.

**NI, Not Interested**:
The lead said no.

**FOK, Find Other KDM**:
This lead is the wrong person: someone else at the company decides, so the next step is to find them, not to call this lead again.

**NR, No Response**:
Called, and nobody answered.

**FU, Fresh Unqualified Lead**:
A new lead nobody has qualified yet. It has no date: a lead to call later is CB with a date, or has a Next action.
_Avoid_: Follow up (a later contact is a Next action, not a status), Unknown (the old code for the same thing, retired)

**NC, Not Contactable**:
The number does not connect.

**RE, Repetitive Entry**:
The same person entered twice; one entry is the repeat.
_Avoid_: Duplicate, repeat

**NNF, No Number Found**:
The lead has no number to call. A landline, a toll-free number or a company's number (a **useless number**) does not count: it is kept, hidden, so the lead is still found by it, but it is never called (owner, 23 Dec 2026). An import leaves out a row with no mobile instead of making it NNF.

**LO, Left Org**:
The lead no longer works at the company.

**NS, IN**:
Old codes, kept as they are for now (owner, 22 Dec 2026).

UNKNOWN is retired: such leads are FU. UNFIT is retired: such leads are IRRELEVANT (owner, 22 Dec: the same meaning).
COLD (called many times by several reps, never picked up), IRRELEVANT (our solution is not at all relevant to them), DC_IRRELEVANT (not a fit, found on the discovery call) and NS (no show for the meeting) stay. NNF, IN and RE are hidden from the pickers; leads that hold them keep them.
