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
			/** A page's own narrow head instead of the menu (TopBar.svelte; the review room). */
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
