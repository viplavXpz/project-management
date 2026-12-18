/** What the helper is told about the page the person is on (AI helper design 5.1). */
export interface PageContext {
	/** The route pattern, e.g. '/projects/[id]/versions'. */
	route: string;
	projectId?: string;
	/** The page's title as the person sees it. */
	title: string;
	/** The walk-throughs the helper may offer. */
	guides: { id: string; title: string; when: string }[];
	/** The stored project draft open on the Create screen: the helper changes this one. */
	draftId?: string;
}
