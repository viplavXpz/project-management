/** The schedule's shapes, from the API contract (`npm run gen:api`), and the view settings. */
import type { components } from '$lib/api/schema';

export type ScheduleView = components['schemas']['ScheduleView'];
export type ScheduleMilestone = components['schemas']['ScheduleMilestone'];
export type ScheduleTask = components['schemas']['ScheduleTask'];
export type SchedulePerson = components['schemas']['SchedulePerson'];
export type ScheduleProject = components['schemas']['ScheduleProject'];
export type ScheduleOverbooked = components['schemas']['ScheduleOverbooked'];
export type ScheduleAgreedHow = components['schemas']['ScheduleAgreedHow'];
export type SchedulePendingChange = components['schemas']['SchedulePendingChange'];

/** One row per person, or one per project. */
export type ViewMode = 'person' | 'project';

export const ZOOMS = ['week', '2w', 'month', 'quarter', 'year'] as const;
export type Zoom = (typeof ZOOMS)[number];

export const ZOOM_LABEL: Record<Zoom, string> = {
	week: 'Week',
	'2w': '2 weeks',
	month: 'Month',
	quarter: 'Quarter',
	year: 'Year'
};

/** Pixels per day at each zoom (D12). */
export const DAY_WIDTH: Record<Zoom, number> = {
	week: 120,
	'2w': 64,
	month: 32,
	quarter: 12,
	year: 4
};

/** A project's health and whose turn it is, from `GET /api/projects` (D11: joined in the web). */
export interface ProjectInfo {
	health: 'on_track' | 'at_risk' | 'late';
	turn: 'studio' | 'client';
}
