/** Shapes of lane B's API answers (the generated contract has them too; kept here so this
 *  folder reads on its own). */
import type { components } from '$lib/api/schema';

export type Today = components['schemas']['TodayResponse'];
export type TodaySection = components['schemas']['TodaySection'];
export type TodayItem = components['schemas']['TodayItem'];
export type DoneItem = components['schemas']['DoneTodayItem'];
export type DaySettings = components['schemas']['DaySettingsBody'];
export type RepView = components['schemas']['SalesRepView'];
export type ParkedPage = components['schemas']['ParkedPage'];
export type ParkedItem = components['schemas']['ParkedItem'];
export type CoverView = components['schemas']['SalesCoverView'];
export type TeamMember = components['schemas']['SalesTeamMember'];
