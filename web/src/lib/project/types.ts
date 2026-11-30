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
