import type { components } from '$lib/api/schema';

type S = components['schemas'];
/** A question a colleague asked about the sent plan. */
export type PlanQuestion = S['PlanQuestionView'];
export type ReviewStateClient = S['ReviewStateClient'];
