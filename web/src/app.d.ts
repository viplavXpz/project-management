import type { components } from '$lib/api/schema';

declare global {
	namespace App {
		interface Locals {
			/** The signed-in person (`GET /api/me`), or null when signed out. */
			me: components['schemas']['MeResponse'] | null;
			/** `GET /api/me` failed with something other than a 401 (5xx, network error). */
			apiUnavailable: boolean;
		}
		interface PageData {
			/** The page's width (spec Part 2, rule 1): 'read' for forms, settings sections, Help and
			 *  notifications (720 px); 'table' for People, Companies and Today (1,600 px); wide
			 *  (1,120 px) when absent. */
			width?: 'read' | 'table' | 'list';
			/** A page's own narrow head instead of the sidebar (TopBar.svelte; the review room). */
			topBar?: {
				title: string;
				back: { label: string; href: string };
				/** The version shown, and the others to switch to. */
				version?: { label: string; others: { label: string; href: string; note?: string }[] };
			};
		}
	}
}

export {};
