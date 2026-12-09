/**
 * Walk-throughs (AI helper design 5.4): a short list of steps written in code, each pointing at a
 * real element on a real page through its `data-guide="…"` mark. No AI is needed to run one.
 */

export interface GuideStep {
	/** The route pattern the step is on, e.g. '/projects/[id]/versions'. */
	page: string;
	/** The `data-guide` value of the element the step points at. */
	target: string;
	/** One or two sentences. */
	text: string;
	/** Wait until this is done before moving on. */
	waitFor?: 'click' | 'navigation';
}

export interface GuideDef {
	id: string;
	title: string;
	/** One line the model reads to choose the walk-through. */
	when: string;
	steps: GuideStep[];
	/** A capability key the walk-through needs. */
	needs?: string;
}
