/**
 * The head of a project, the same on every one of its pages (Overview, Versions, Files, History,
 * People): the title, the line under it and the buttons never change between tabs, so nothing
 * on the page moves when a tab is pressed.
 */
import type { components } from '$lib/api/schema';
import { deliveryLine } from '$lib/client/words';
import type { ClientProgress } from '$lib/home/types';
import type { ClientProject, ContactView, DateChange, PeopleStudio, StudioPlan, StudioProjectPerson } from './types';

type Overview = components['schemas']['ProjectOverview'];

/** What the studio's project head shows, and what its People panel needs. */
export interface StudioHead {
	project: Overview['project'];
	today: string;
	/** Everyone on the project by name: the client's people, then who works on a milestone. */
	everyone: string[];
	projectPeople: PeopleStudio | null;
	studioPeople: StudioProjectPerson[] | null;
	contact: ContactView | null;
	/** UX 10.9: who leads the project (the client's contact at the studio, else its maker). */
	lead: { user_id: string; name: string } | null;
	planStatus: StudioPlan['plan_status'];
	/** The client has been sent a plan at least once: from then on there can be an answer to record. */
	planEverSent: boolean;
	milestoneCount: number;
	/** The day the client got the final files, on a delivered project. */
	deliveredOn: string | null;
	/** A plan or a date change waits for the client's decision. */
	decisionWaits: boolean;
	/** Open comments by milestone (only those that have some), for the Versions page. */
	openComments?: Record<string, number>;
}

export function studioHead(p: {
	overview: Overview;
	plan: StudioPlan;
	dateChanges: DateChange[];
	projectPeople: PeopleStudio | null;
	studioPeople: StudioProjectPerson[] | null;
	contact: ContactView | null;
}): StudioHead {
	const names = (p.projectPeople?.people ?? []).filter((x) => x.status !== 'withdrawn').map((x) => x.name);
	const working = p.overview.milestones.flatMap((m) => m.people ?? []).map((x) => x.name);
	return {
		project: p.overview.project,
		today: p.overview.today,
		everyone: [...new Set([...names, ...working])],
		projectPeople: p.projectPeople,
		studioPeople: p.studioPeople,
		contact: p.contact,
		lead: p.overview.lead ?? null,
		planStatus: p.plan.plan_status,
		planEverSent: p.plan.ever_sent,
		milestoneCount: p.overview.milestones.length,
		deliveredOn: p.overview.project.stage === 'delivered' ? (p.overview.milestones.find((m) => m.latest_version?.is_final)?.latest_version?.given_on ?? null) : null,
		decisionWaits: p.plan.plan_status === 'sent' || p.dateChanges.some((c) => c.status === 'pending'),
		openComments: Object.fromEntries(p.overview.milestones.filter((m) => (m.comments?.open ?? 0) > 0).map((m) => [m.id, m.comments!.open]))
	};
}

/** The client's project head: the project's name, where it sits and its one delivery fact. */
export interface ClientHead {
	title: string;
	parent?: { label: string; href: string };
	meta: string;
}

export function clientHead(project: ClientProject, progress: ClientProgress, others: { id: string; name: string }[]): ClientHead {
	// The list only exists with two or more running projects (with one, it opens that project).
	const parent =
		others.length + (project.archived ? 0 : 1) > 1
			? { label: 'Your projects', href: '/' }
			: others.length === 1
				? { label: others[0].name, href: `/projects/${others[0].id}` }
				: undefined;
	return { title: project.name, parent, meta: deliveryLine(project, progress.files_ready?.released_on, progress.today) };
}
