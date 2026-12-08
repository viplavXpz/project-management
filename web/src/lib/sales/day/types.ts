/** Shapes of lane B's API answers (the generated contract has them too; kept here so this
 *  folder reads on its own). */
import type { components } from '$lib/api/schema';

export type Today = components['schemas']['TodayResponse'];
export type TodaySection = components['schemas']['TodaySection'];
export type TodayItem = components['schemas']['TodayItem'];
export type DaySettings = components['schemas']['DaySettings'];
export type RepView = components['schemas']['RepView'];
export type ParkedPage = components['schemas']['ParkedPage'];
export type ParkedItem = components['schemas']['ParkedItem'];
export type CoverView = components['schemas']['CoverView'];
export type TeamMember = components['schemas']['TeamMember'];
