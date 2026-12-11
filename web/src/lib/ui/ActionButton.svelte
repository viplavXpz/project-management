<script lang="ts">
	/**
	 * Draws an `Action` as a button or a link in one of the three button looks. With `action.reason`
	 * the button is greyed (the kit's `.btn[aria-disabled]`), presses do nothing, and the reason is
	 * visible text beside it, linked by `aria-describedby`.
	 */
	import type { Action } from './types';

	let { action, look = 'main', class: className = '' }: {
		action: Action;
		look?: 'main' | 'quiet' | 'text';
		class?: string;
	} = $props();

	const uid = $props.id();
	const cls = $derived(`btn ${look === 'main' ? '' : look} ${className}`);
</script>

{#snippet button()}
	<button
		type="button"
		class={cls}
		aria-label={action.name}
		aria-disabled={action.busy || action.reason ? 'true' : undefined}
		aria-describedby={action.reason ? `${uid}-why` : undefined}
		data-testid={action.testid}
		data-guide={action.guide}
		onclick={() => {
			if (!action.busy && !action.reason) action.onclick?.();
		}}>{action.busy ? (action.busyLabel ?? action.label) : action.label}</button
	>
{/snippet}

{#if action.reason}
	<span class="with-reason">
		{@render button()}
		<span class="reason" id="{uid}-why">{action.reason}</span>
	</span>
{:else if action.href}
	<a class={cls} href={action.href} aria-label={action.name} data-testid={action.testid} data-guide={action.guide}>{action.label}</a>
{:else}
	{@render button()}
{/if}
