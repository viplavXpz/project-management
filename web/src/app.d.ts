import type { components } from '$lib/api/schema';

declare global {
	namespace App {
		interface Locals {
			/** The signed-in person (`GET /api/me`), or null when signed out. */
			me: components['schemas']['MeResponse'] | null;
		}
	}
}

export {};
