<script lang="ts">
	/**
	 * "Back to People", after a chevron: the way out of a detail page. A real link to the page's parent (it works
	 * without JavaScript and in a new tab); when the person came from another page of the app, a
	 * click steps back there instead, with their filters and scroll as they left them.
	 *
	 * ```svelte
	 * <BackLink parent={{ label: 'People', href: '/sales/people' }} />
	 * ```
	 */
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { backAction, backLink, type BackParent } from './back';
	import { trail } from './back-history.svelte';
	import Icon from './Icon.svelte';
	import { CHEVRON_LEFT } from './icons';

	let { parent, exact = false, testid = 'back-link' }: {
		parent: BackParent;
		/** Always go to `parent`, never to the page before (a pane inside one page, like the inbox thread). */
		exact?: boolean;
		testid?: string;
	} = $props();

	const back = $derived(backLink({ parent, previous: exact ? null : trail.previous, current: page.url.href, origin: page.url.origin }));

	function click(e: MouseEvent) {
		const how = backAction(back.viaHistory, exact ? 0 : trail.extra);
		if (how === 'link' || e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
		e.preventDefault();
		if (how === 'history') history.back();
		else void goto(back.href);
	}
</script>

<!-- The kit's chevron, not a typed arrow (UI audit 24 Dec, no. 20). -->
<a class="back-link" href={back.href} onclick={click} data-testid={testid}><Icon path={CHEVRON_LEFT} size={18} />{back.label}</a>

<style>
	.back-link {
		display: flex;
		width: fit-content;
		align-items: center;
		gap: var(--space-1);
		/* The chevron's own white space stands before the text's edge: pull it back onto the content edge. */
		margin-inline-start: -4px;
		min-height: var(--hit);
		font: var(--t-body);
		color: var(--text);
		text-decoration: none;
	}
	.back-link:hover {
		color: var(--text-strong);
		text-decoration: underline;
	}
</style>
