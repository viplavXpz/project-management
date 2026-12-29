<script lang="ts">
	/** The sales pills at the foot of the sidebar's menu: the call not logged yet, and the leads that
	 *  need an email (on Today the header has that one). */
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_RIGHT, PHONE } from '$lib/ui/icons';
	import { firstName } from '../people/brief';
	import NeedsEmailPill from './NeedsEmailPill.svelte';
	import { pills } from './pills.svelte';

	let { folded = false }: { folded?: boolean } = $props();

	const unlogged = $derived(pills.unlogged);
	const full = $derived(unlogged?.name ? `Your call to ${unlogged.name} is not logged yet.` : 'A call is not logged yet.');
	const short = $derived(unlogged?.name ? `Call to ${firstName(unlogged.name)} not logged` : 'A call is not logged');
</script>

{#if unlogged}
	<div class="unlogged" role="status" data-testid="wrapup-banner">
		<a href={unlogged.href} class:folded title={`${full} Log it now`} data-testid="wrapup-banner-open">
			<Icon path={PHONE} size={16} />
			{#if !folded}<span class="words" aria-hidden="true">{short}</span><span class="go" aria-hidden="true"><Icon path={CHEVRON_RIGHT} size={14} /></span>{:else}<span class="dot" aria-hidden="true"></span>{/if}
			<span class="sr-only">{full} Log it now</span>
		</a>
	</div>
{/if}
{#if pills.emails > 0 && !pills.today}
	<div class="mail" class:folded><NeedsEmailPill {folded} /></div>
{/if}

<style>
	a {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 32px;
		padding: 0 var(--space-3);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-input);
		background: var(--surface-2);
		color: var(--text-strong);
		font: var(--t-label);
		text-decoration: none;
	}
	a:hover {
		background: var(--surface-3);
	}
	a.folded {
		justify-content: center;
		gap: var(--space-1);
		padding: 0;
	}
	.words {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.go {
		display: inline-flex;
		flex: none;
		margin-inline-start: auto;
		color: var(--text-2);
	}
	.dot {
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: var(--text-strong);
	}
	.mail {
		display: grid;
	}
	@media (pointer: coarse) {
		a {
			min-height: var(--hit);
		}
	}
</style>
