<script lang="ts">
	/**
	 * The name of a view being saved (or renamed), with "Who can see it" when the person may share
	 * with the team ("Only me" or "The whole team"). Used by the view menu and by the "Save as new
	 * view" button beside the filter chips.
	 */
	import ActionButton from '../ActionButton.svelte';
	import Select from '../Select.svelte';

	let { rename = false, name = '', canShare = false, id = 'view-name', onsubmit, onback }: {
		rename?: boolean;
		name?: string;
		canShare?: boolean;
		id?: string;
		onsubmit: (name: string, team: boolean) => void;
		onback: () => void;
	} = $props();

	// svelte-ignore state_referenced_locally
	let draft = $state(name);
	let who = $state('me');

	function submit() {
		const text = draft.trim();
		if (!text || text.length > 60) return;
		onsubmit(text, canShare && !rename && who === 'team');
	}
</script>

<form class="name" onsubmit={(e) => { e.preventDefault(); submit(); }}>
	<label for={id}>{rename ? 'New name' : 'Name of the new view'}</label>
	<input {id} class="input" maxlength="60" bind:value={draft} data-testid="view-name" />
	{#if canShare && !rename}
		<Select
			id={`${id}-who`}
			label="Who can see it"
			value={who}
			options={[
				{ value: 'me', label: 'Only me' },
				{ value: 'team', label: 'The whole team' }
			]}
			onValueChange={(v) => (who = v)}
		/>
	{/if}
	<div class="actions">
		<ActionButton action={{ label: rename ? 'Rename' : 'Save view', onclick: submit, reason: draft.trim() ? undefined : 'Type a name first.', testid: 'view-name-save' }} />
		<button type="button" class="btn text" onclick={onback}>{rename ? 'Back' : 'Cancel'}</button>
	</div>
</form>

<style>
	.name {
		display: grid;
		gap: var(--space-2);
		min-width: 260px;
	}
	.actions {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
</style>
