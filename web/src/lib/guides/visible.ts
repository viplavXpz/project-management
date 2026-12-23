import type { GuideDef } from './types';

/** Whether a walk-through starts on a project's page (it needs a project to be shown on). */
export const onProject = (guide: Pick<GuideDef, 'steps'>): boolean => (guide.steps[0]?.page ?? '').includes('[id]');

/** The bits of the signed-in person that decide which walk-throughs they may see. */
export interface GuideWho {
	/** `studio` or `client`. */
	side?: string | null;
	studio_caps?: string[];
	project_caps?: Record<string, string[]>;
}

/**
 * Whether a person may be shown a walk-through. Walk-throughs are for the studio's people only
 * (controller ruling): a client is offered none, whatever their rights. For the studio it needs
 * no right, or they hold it studio-wide or on at least one project. (The page itself still checks;
 * a step whose button is not there says so.)
 */
export function guideAllowed(guide: Pick<GuideDef, 'needs'>, me: GuideWho | null | undefined): boolean {
	if (me?.side !== 'studio') return false;
	if (!guide.needs) return true;
	if (me.studio_caps?.includes(guide.needs)) return true;
	return Object.values(me.project_caps ?? {}).some((caps) => caps.includes(guide.needs!));
}

/**
 * The walk-throughs a person is offered on the Help page: those they may see, and one that starts
 * on a project only when they have a project to show it on (UI audit 23 Dec, no. 54: a sales rep
 * was offered "Find a project's final files" with a greyed "Show me" and no reason).
 */
export function offered<G extends Pick<GuideDef, 'needs' | 'steps'>>(all: G[], me: GuideWho | null | undefined, projects: number): G[] {
	return all.filter((g) => guideAllowed(g, me) && (projects > 0 || !onProject(g)));
}
