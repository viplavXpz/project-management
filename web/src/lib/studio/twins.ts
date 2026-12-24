/**
 * Projects that share a name are told apart as the Projects list tells them: "Alpha (started Tue
 * 24 Nov)" (UI audit 23 Dec, round 2, 26). Home's "Needs you" and the project header read the
 * person's project list for it once, in the browser, and keep it a few minutes.
 */
import { rowDay } from '$lib/format';

export type Named = { id: string; name: string; created_on?: string | null };

const key = (name: string) => name.trim().toLowerCase();

/** The day each project was started, by id, for the projects whose name another one shares. */
export function twinStarts(all: Named[]): Record<string, string> {
	const seen = new Map<string, number>();
	for (const p of all) seen.set(key(p.name), (seen.get(key(p.name)) ?? 0) + 1);
	return Object.fromEntries(all.filter((p) => (seen.get(key(p.name)) ?? 0) > 1 && p.created_on).map((p) => [p.id, p.created_on as string]));
}

/** The project's name, with the day it was started when another project has the same name. */
export function twinName(name: string, started: string | undefined, today?: string): string {
	return started ? `${name.trim()} (started ${rowDay(started, today)})` : name;
}

const KEEP_MS = 5 * 60 * 1000;
let kept: { at: number; list: Promise<Record<string, string>> } | null = null;

/** `twinStarts` of the person's projects (an empty answer when the list does not load). */
export function loadTwinStarts(): Promise<Record<string, string>> {
	if (typeof window === 'undefined') return Promise.resolve({});
	if (kept && Date.now() - kept.at < KEEP_MS) return kept.list;
	// The client is loaded here, in the browser only (it reads the app's environment).
	const list = import('$lib/api/client')
		.then(({ api }) => api(fetch, '/api/projects'))
		.then(async (r) => (r.ok ? twinStarts((await r.json()) as Named[]) : {}))
		.catch(() => ({}));
	kept = { at: Date.now(), list };
	return list;
}
