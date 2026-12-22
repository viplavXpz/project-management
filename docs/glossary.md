# Glossary: one name per thing (UX review 2.1, 16 Dec 2026)

The words people read on screen. Code identifiers and API fields keep their old names (`people`,
`owner`, `jobs`, `/sales/people`, `/settings/people`); only what people read follows this table.

| Thing | Say | Don't say | Where you see it |
|---|---|---|---|
| A person the sales team is selling to | **Lead** (Leads) | person, people, contact | Sales menu "Leads", "Add lead", "Open lead", the company page's "Leads" |
| Someone who works at the studio (staff or freelancer) | **Staff** | People, studio people, team members | Settings › Staff, Find's "Staff" group |
| The people on one project | **Team** | People | The project's "Team" tab |
| The page of the reps' day | **Team board** | Team | Sales team › Team board |
| Who is in sales, and each rep's settings | **Sales team** | Team | Settings › Sales › Sales team |
| A business (prospect or client) | **Company**; "client" or "prospect" is its stage | Client (as the record), account | New project's "Company" field, Settings › Client companies, "Add company" |
| The rep responsible for a lead | **Rep** | Owner | Leads' "Rep" column, the lead page's "Rep:", Parked's "Rep:", Add lead's "Rep" |
| What happens next with a lead: the day (and time), Call / Email / WhatsApp, what we are waiting for | **Next action** (17 Dec) | Follow-up, follow up | Leads' "Next action" column and filter, Set next action, Add lead, the outcome form, Today's "Next actions due", the company page's Leads, the CSV export |
| A lead someone typed in (not imported) | Source **Added by hand** (17 Dec) | manual | The brief's "Came from", Leads' "Source" |
| A planned step of a project | **Milestone** | job | Plan, Overview, Schedule |
| A piece of a milestone | **Task** | job | My work, Schedule |
| Giving a milestone or task to someone else | **Reassign** | Give a job away / to someone else | Home, Schedule |
| Writing down what the client decided | **Record the client's answer** | Record client reply | Project, review room, Final delivery |
| QC's approve button | **Pass** | Passed | Review room's QC bar |
| A milestone where the client gives feedback | **Review milestone** (22 Dec) | Review step | Create project, project Details, the rounds lines, the AI helper |
| The role that runs the reps | **Sales manager** (22 Dec) | Sales lead (a lead is a person being sold to) | Settings (Staff and Roles), messages that send a rep to them |
| A new lead nobody has qualified yet | Status **Fresh Unqualified Lead** (FU), no date | New lead, Unknown, Follow up | The status picker, Leads, imports |
| How many review rounds a project includes (studio side) | **Review rounds** | Feedback rounds | New project, project Details, Review rounds panel |
| Where a new project's milestones come from | **Plan template** | Template, Plan | New project |
| A project's type ("Product film") | **Kind of project** | Kind of job | New project, project Details |

A follow-up *message* (the WhatsApp or email sent after a call, "Use for follow-ups" on a template)
keeps its name: it is a message, not the lead's next action.

The client's own screens keep "Feedback rounds": it is the word the client uses for sending
feedback, and the client never sees the studio's "Review rounds".

## Dates and times (UX review 2.2)

One 24-hour clock everywhere ("13:30", never "1:30 pm"), and two forms, both from `web/src/lib/format.ts`:

| Form | Looks like | Use for | Function |
|---|---|---|---|
| Short day | Sun 13 Dec (Sun 13 Dec 2027 in another year) | Rows, sentences, pickers | `formatDay`, `rowDay`, `dayAt` |
| Short moment | Sun 13 Dec, 13:30 | Rows, sentences | `shortWhen`, `dayAndClock` |
| Clock | 13:30 | Inside a day already named | `clock`, `clockAt` |
| Long moment | 13 Dec 2026, 13:30 IST | Records: Audit, "Sent …" | `formatInstant` |

Messages that go to leads and clients (WhatsApp, email) may keep "3:30 pm": that is their wording,
not the app's.
