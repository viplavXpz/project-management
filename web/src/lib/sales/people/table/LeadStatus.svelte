<script lang="ts">
	/**
	 * A lead's status as it is shown in a list (UX review 3.5): the status's own name in a grey pill,
	 * whole, and "Late" as its own red pill beside it when the follow-up is late. "Late" used to be
	 * inside the status pill ("Late: Mail broch…"), so the name was the part that got cut. The whole
	 * does not shrink in a flex row (a phone row's name wraps instead); in a narrow table column only
	 * the name's pill gives way, never "Late".
	 */
	import Status from '$lib/ui/Status.svelte';

	let { label, late = false }: { label: string; late?: boolean } = $props();
</script>

<span class="lead-status">
	{#if late}<Status kind="late" text="Late" />{/if}
	<Status kind="neutral" text={label} />
</span>

<style>
	.lead-status {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		flex: none;
		max-width: 100%;
	}
	.lead-status > :global(.ui-pill:first-child:not(:last-child)) {
		flex: none;
	}
</style>
