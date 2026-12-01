import type { components } from '$lib/api/schema';

type S = components['schemas'];

export type StudioProject = S['ProjectSummaryStudio'];
export type ClientProject = S['ProjectSummaryClient'];
export type StudioMilestone = S['MilestoneStudioView'];
export type ClientMilestone = S['MilestoneClientView'];
export type Task = S['TaskView'];
export type Person = S['PersonRef'];
export type StudioPlan = S['PlanStudioView'];
export type ClientPlan = S['PlanClientView'];
export type DateChange = S['DateChangeView'];
export type DelayFlag = S['DelayFlagView'];
export type SendResult = S['SendResult'];

export type WorkStatus = 'not_started' | 'in_progress' | 'done';
export type MilestoneKind = 'review' | 'internal' | 'delivery';
/** What a change request asks the client to approve. */
export type ChangeKind = 'move' | 'remove' | 'make_internal';
export type PeopleStudio = S['ProjectPeopleStudio'];
export type PeopleClient = S['ProjectPeopleClient'];
export type StudioProjectPerson = S['StudioProjectPerson'];

// Client decisions recorded by the studio, and the project history (Plan 3B).
/** How the client agreed outside the portal. */
export type Channel = S['Channel'];
export type AgreementBody = S['AgreementBody'];
export type OnBehalfClient = S['OnBehalfClient'];
export type OnBehalfStudio = S['OnBehalfStudio'];
export type HistoryKind = S['HistoryKind'];
export type HistoryEntryClient = S['HistoryEntryClient'];
export type HistoryEntryStudio = S['HistoryEntryStudio'];
export type HistoryEntry = HistoryEntryClient | HistoryEntryStudio;
export type PlanConfirmedFacts = S['PlanConfirmedFacts'];
export type DateChangeFacts = S['DateChangeFacts'];
export type FinalsFacts = S['FinalsFacts'];
export type ReviewEventFacts = S['ReviewEventFacts'];
export type ProjectPersonStudio = S['ProjectPersonStudio'];
/** A history line that is not a decided entry (for example a request the studio withdrew). */
export interface HistoryTrace {
	id: string;
	/** The day (`YYYY-MM-DD`), IST. */
	day: string;
	text: string;
}

// Plan 6 S2: the project's client contact (studio side) and what the client reads of it.
export type ContactView = S['ContactView'];
/** What a client sees of the contact: a name and an email. Never an id, never a number. */
export interface ClientContact {
	name: string;
	email?: string | null;
}
