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

/** The day each project was started, by id, for every project of the list that says it. */
export function projectStarts(all: Named[]): Record<string, string> {
	return Object.fromEntries(all.filter((p) => p.created_on).map((p) => [p.id, p.created_on as string]));
}

/**
 * The Schedule's names for projects that share one, worked out from the projects on the schedule
 * itself (round 4, stu 5: the viewer's own project list missed a twin they are not on). A twin is
 * told apart by a fact that does not move with the window (round 5, stu 3: the earliest bar in view
 * changed as the board scrolled): the day it was started, worded as the Projects list words it,
 * "Alpha (started Tue 24 Nov)", when the viewer's own list gives it and no twin started that day;
 * otherwise its code, "Alpha (P-007)". Only twins are named; the rest keep their name.
 */
export function scheduleTwinNames(
	projects: { id: string; name: string; code: string }[],
	starts: Record<string, string>,
	today?: string
): Record<string, string> {
	const seen = new Map<string, number>();
	for (const p of projects) seen.set(key(p.name), (seen.get(key(p.name)) ?? 0) + 1);
	const twins = projects.filter((p) => (seen.get(key(p.name)) ?? 0) > 1);
	const out: Record<string, string> = {};
	for (const p of twins) {
		const day = starts[p.id];
		const shared = !day || twins.some((o) => o.id !== p.id && key(o.name) === key(p.name) && starts[o.id] === day);
		out[p.id] = shared ? `${p.name.trim()} (${p.code})` : twinName(p.name, day, today);
	}
	return out;
}

const KEEP_MS = 5 * 60 * 1000;
let kept: { at: number; list: Promise<Named[]> } | null = null;

/** The person's projects, read once in the browser and kept a few minutes (empty when it fails). */
function loadProjects(): Promise<Named[]> {
	if (typeof window === 'undefined') return Promise.resolve([]);
	if (kept && Date.now() - kept.at < KEEP_MS) return kept.list;
	// The client is loaded here, in the browser only (it reads the app's environment).
	const list = import('$lib/api/client')
		.then(({ api }) => api(fetch, '/api/projects'))
		.then(async (r) => (r.ok ? ((await r.json()) as Named[]) : []))
		.catch(() => []);
	kept = { at: Date.now(), list };
	return list;
}

/** `twinStarts` of the person's projects (an empty answer when the list does not load). */
export function loadTwinStarts(): Promise<Record<string, string>> {
	return loadProjects().then(twinStarts);
}

/** `projectStarts` of the person's projects (an empty answer when the list does not load). */
export function loadProjectStarts(): Promise<Record<string, string>> {
	return loadProjects().then(projectStarts);
}
