<script lang="ts">
	import type { components } from '$lib/api/schema';

	type Group = components['schemas']['CapGroup'];

	let {
		groups,
		selected = $bindable([]),
		disabled = false
	}: { groups: Group[]; selected: string[]; disabled?: boolean } = $props();
</script>

<div class="groups">
	{#each groups as group (group.group)}
		<fieldset>
			<legend>{group.group}</legend>
			{#each group.caps as cap (cap.key)}
				<label class="cap">
					<input type="checkbox" value={cap.key} bind:group={selected} {disabled} />
					<span>{cap.label}</span>
				</label>
			{/each}
		</fieldset>
	{/each}
</div>

<style>
	.groups {
		display: grid;
		gap: var(--space-4);
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 18rem), 1fr));
	}
	fieldset {
		margin: 0;
		padding: var(--space-3) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
	}
	legend {
		padding: 0 var(--space-2);
		color: var(--text-strong);
		font-weight: 600;
	}
	.cap {
		display: flex;
		align-items: flex-start;
		gap: var(--space-2);
		min-height: 44px;
		padding: var(--space-1) 0;
		cursor: pointer;
	}
	.cap input {
		width: 18px;
		height: 18px;
		margin-top: 3px;
		accent-color: var(--accent);
	}
</style>
