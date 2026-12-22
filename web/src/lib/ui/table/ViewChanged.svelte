<script lang="ts">
	/**
	 * What to do with a view that has been changed: "Save changes" (when it is a saved view the
	 * person may save over), "Save as new view" and "Discard". It stands in the row of filter chips,
	 * at the right, so the toolbar's buttons never move when a view changes.
	 */
	import ActionButton from '../ActionButton.svelte';
	import Popover from '../Popover.svelte';
	import SaveViewForm from './SaveViewForm.svelte';
	import type { ViewItem } from './view';

	let { current, canShare = false, busy = false, onsave, ondiscard, onsaveas }: {
		/** The saved view on screen; undefined for the built-in one. */
		current?: ViewItem;
		canShare?: boolean;
		busy?: boolean;
		onsave: () => void;
		ondiscard: () => void;
		onsaveas: (name: string, team?: boolean) => void;
	} = $props();

	let open = $state(false);
	const saveReason = $derived(!current ? undefined : current.can_edit ? undefined : 'Only the sales manager can save over a team view.');
</script>

<span class="changed" data-testid="view-changed">
	{#if current}<ActionButton look="main" action={{ label: 'Save changes', onclick: onsave, busy, reason: saveReason, testid: 'view-save' }} />{/if}
	<Popover bind:open label="Save as a new view" titled align="end">
		{#snippet trigger({ props })}
			<button {...props} type="button" class="btn quiet" data-testid="view-save-as-new">Save as new view</button>
		{/snippet}
		<SaveViewForm {canShare} id="view-name-changed" onback={() => (open = false)} onsubmit={(name, team) => ((open = false), onsaveas(name, team))} />
	</Popover>
	<button type="button" class="btn quiet" onclick={ondiscard} data-testid="view-discard">Discard</button>
</span>

<style>
	.changed {
		display: inline-flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
</style>
