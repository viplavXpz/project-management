/**
 * The client's progress and home shapes (Plan 6), from the generated contract. What waits on
 * the client is decided once, on the server (`domain::needs_you`); the web only words it.
 */
import type { components } from '$lib/api/schema';

type S = components['schemas'];
export type ClientProgress = S['ClientProgress'];
export type NeedItem = S['NeedItem'];
export type NeedKind = S['NeedKind'];

// The client home (S4).
export type ClientHome = S['ClientHome'];
export type HomeProjectView = S['HomeProjectView'];
export type RecentEntry = S['RecentEntry'];
export type ProgressStep = S['ProgressStep'];
