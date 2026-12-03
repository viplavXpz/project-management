# Where the 93 controls of the old project page went

The studio project page had 93 controls on the sample project "Alpha" with three people in the studio (`ux-review/lead.md`, section 4). This is where each one is now. "Panel" is the one side panel (a full-screen sheet below 1024 px). Every permission check is the old one: a control somebody may not use is not there, and the server refuses it as before.

| # | Old control | n | Now | Presses to reach |
|---|---|---|---|---|
| 1 | Back to all projects | 1 | "Home" above the title | 1 |
| 2 | Open review | 1 | "Open" on the milestone's line | 1 |
| 3 | Versions and review (link) | 1 | "Versions" at the foot; "Add files" on the milestone's line | 1 |
| 4 | Milestone status (internal, delivery) | 2 | The row's status, saved on choosing, with Undo; also in the panel. Done is not offered for the final delivery | 2 |
| 5 | People tick boxes | 12 | The row's people cell, saved when the list closes, with Undo; also the panel and the plan table | 2 |
| 6 | Save people | 4 | Gone: the cell saves itself. "Access ends" is still asked | 0 |
| 7 | Starts, Ends | 8 | The row's dates cell with Undo; fields in the panel; the plan table | 3 |
| 8 | Note to client: text, save, clear, also send | 4 | "Write" or "Change" at the foot opens one dialog with all four. Also from "Write the reason" on a late milestone | 1 |
| 9 | Brief and references (link) | 1 | "Files" at the foot | 1 |
| 10 | Save milestone | 4 | One "Save milestone" in the panel, only when something changed; one "Save plan" for the table | 1 |
| 11 | Record plan confirmation | 1 | "Client said…" in the head ("Yes to the plan") and on the home row | 1 |
| 12 | Record the client's approval or decline of a date (shown twice) | 2 | "Client said…" (yes or no to the date): head, home row, the milestone's "…" and panel | 1 |
| 13 | Send plan, Send again | 1 | "Send plan" under the milestones; "Send the plan again" in the head's "…" while it waits | 1 |
| 14 | Final delivery (link) | 1 | "Final files" on the Final delivery milestone; also from Files | 1 |
| 15 | Split into tasks | 4 | The task line in the milestone's panel | 1 |
| 16 | Add a milestone: 4 fields, button | 5 | "Add milestone" opens the panel with the four fields; also in the plan table | 1 |
| 17 | Milestone name | 4 | Panel and plan table | 1 |
| 18 | Invite: name, contact, role, button | 4 | People panel (the faces in the head) | 1 |
| 19 | Flag a client delay: 4 fields, button | 5 | Late feedback is recorded by the server and offered on the home. By hand: "…", Client delays; the expected day fills itself from the milestone | 2 |
| 20 | History links | 2 | One link at the foot. The export is in that page's "…" | 1 |
| 21 | Milestone kind | 4 | Panel and plan table ("Client review" or "Studio work"); locked when agreed, as before | 1 |
| 22 | Remove milestone | 2 | The row's "…" and the foot of the panel; plan table. Asks first | 2 |
| 23 | Move up, move down | 8 | The row's "…", with Undo; plan table | 2 |
| 24 | Withdraw request (shown twice) | 2 | The row's "…" and the panel. Asks first | 2 |
| 25 | Agreed date (disabled copy) | 2 | Deleted as a field: "Agreed Fri 4 Dec" under the row's dates and in the panel | 0 |
| 26 | Client person's role | 2 | People panel, changed in place | 2 |
| 27 | Remove a client person | 2 | The person's "…" in the People panel. Asks first, names the last decider | 2 |
| 28 | Client contact: menu, save | 2 | People panel, changed in place | 2 |
| 29 | Edit details (opens 4 fields) | 1 | "…", Project details. The client company too, while nothing has reached a client | 2 |
| 30 | Archive | 1 | "…", and "Archive" on the home after delivery. Asks first, and Undo | 2 |
| | **Total** | **93** | | |

"Presses to reach" was counted by reading the page, opening a "…" as one press; typing and the confirm are not in it.

## The ones that only show in some states (not in the 93)

| Old control | Now |
|---|---|
| Open the feedback board | "Comments" on a milestone's line with open comments. The address stays |
| Ask to change an agreed date (form of up to 7 fields) | One dialog: "Ask the client" or "They already agreed". From the row's "…", the panel, a later date in the row or panel, and the home |
| Ask to make it internal, Ask to remove | Foot of the milestone's panel, same dialog |
| Keep these dates (template) | Panel, beside "These dates came from the template" |
| Remove a studio person | The person's "…" in the People panel |
| Resend, Cancel invitation | The person's "…" in the People panel; "Invite again" on the home row |
| Reopen review | The row's "…" and the panel. Reason required |
| Mark not counted | "…", Review rounds. Reason required |
| Accept or decline an extra round | "Answer" in Now and on the home |
| Task name, dates, artist, status, save, remove | In place in the panel, each saved in order; "…" removes |
| Bring back from the archive | The head's "…" |
| Delete or restore an archived project's media (Admin) | On the archived project's page. The project's name is typed to confirm (was the code) |
| Watermark | "…", Watermark. (The 4K setting left the screens in the small-server plan: one 1080p copy is made.) |
| Earlier date requests with notes | "Earlier date changes" in the milestone's panel; decisions also in History. A request about a milestone that was removed is in History only |
| Reviews section (who approved, how, the note) | "…", Review rounds, and History |

## Gone on purpose

- Board view (owner answer 7). `/?view=board` opens the home.
- The project code on screen (owner answer 7). It stays in the database, the audit and the export's file name.
- The counters and filters of the old list. `/?filter=…` opens the home at the matching group.
- The stage dots, "No changes to save", "Fill in …" hints, the second set of Record and Withdraw buttons, "Open as a page".
