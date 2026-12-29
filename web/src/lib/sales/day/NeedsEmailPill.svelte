<script lang="ts">
	/** "3 need an email": the small pill that opens the list (`NeedsEmailCard`). In the Today header,
	 *  in the sidebar on the other sales pages (folded: the icon and the number), and at the foot of
	 *  a phone's other sales pages. Nothing is drawn while no lead needs one. */
	import Icon from '$lib/ui/Icon.svelte';
	import { CHEVRON_RIGHT, MAIL } from '$lib/ui/icons';
	import { pillText } from './needs-email';
	import { pills } from './pills.svelte';

	let { folded = false }: { folded?: boolean } = $props();
</script>

{#if pills.emails > 0}
	<button type="button" class="pill" class:folded aria-haspopup="dialog" aria-label={folded ? pillText(pills.emails) : undefined} title={folded ? pillText(pills.emails) : undefined} onclick={() => (pills.open = true)} data-testid="needs-email-pill">
		<Icon path={MAIL} size={16} />
		{#if folded}<span class="n" aria-hidden="true">{pills.emails}</span>{:else}<span class="words">{pillText(pills.emails)}</span><span class="go" aria-hidden="true"><Icon path={CHEVRON_RIGHT} size={14} /></span>{/if}
	</button>
{/if}

<style>
	.pill {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		flex: none;
		min-height: 32px;
		padding: 0 var(--space-3);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-input);
		background: var(--surface-2);
		color: var(--text-strong);
		font: var(--t-label);
		white-space: nowrap;
		cursor: pointer;
	}
	.pill:hover {
		background: var(--surface-3);
	}
	.go {
		display: inline-flex;
		margin-inline-start: auto;
		color: var(--text-2);
	}
	.folded {
		justify-content: center;
		gap: var(--space-1);
		padding: 0;
	}
	@media (pointer: coarse) {
		.pill {
			min-height: var(--hit);
		}
	}
</style>
