import type { GuideDef } from './types';

/** The bits of the signed-in person that decide which walk-throughs they may see. */
export interface GuideWho {
	studio_caps?: string[];
	project_caps?: Record<string, string[]>;
}

/**
 * Whether a person may be shown a walk-through: it needs no right, or they hold it studio-wide or
 * on at least one project. (The page itself still checks; a step whose button is not there says so.)
 */
export function guideAllowed(guide: Pick<GuideDef, 'needs'>, me: GuideWho | null | undefined): boolean {
	if (!guide.needs) return true;
	if (!me) return false;
	if (me.studio_caps?.includes(guide.needs)) return true;
	return Object.values(me.project_caps ?? {}).some((caps) => caps.includes(guide.needs!));
}
