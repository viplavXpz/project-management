<script lang="ts">
	/** Draws an `Action` as a button or a link in one of the three button looks. */
	import type { Action } from './types';

	let { action, look = 'main', class: className = '' }: {
		action: Action;
		look?: 'main' | 'quiet' | 'text';
		class?: string;
	} = $props();

	const cls = $derived(`btn ${look === 'main' ? '' : look} ${className}`);
</script>

{#if action.href}
	<a class={cls} href={action.href} aria-label={action.name} data-testid={action.testid} data-guide={action.guide}>{action.label}</a>
{:else}
	<button
		type="button"
		class={cls}
		aria-label={action.name}
		aria-disabled={action.busy ? 'true' : undefined}
		data-testid={action.testid}
		data-guide={action.guide}
		onclick={() => {
			if (!action.busy) action.onclick?.();
		}}>{action.busy ? (action.busyLabel ?? action.label) : action.label}</button
	>
{/if}
