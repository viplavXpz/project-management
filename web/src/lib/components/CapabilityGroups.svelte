<script lang="ts">
	import type { components } from '$lib/api/schema';

	type Group = components['schemas']['CapGroup'];

	let {
		groups,
		selected = $bindable([]),
		fixed = false
	}: {
		groups: Group[];
		selected: string[];
		/** A built-in role's boxes: shown as they are, in the tab order, and refuse a change
		 *  (`aria-disabled`, not `disabled`, so they are read out and reached). */
		fixed?: boolean;
	} = $props();
</script>

<div class="groups">
	{#each groups as group (group.group)}
		<fieldset>
			<legend>{group.group}</legend>
			{#each group.caps as cap (cap.key)}
				<label class="cap">
					<input
						type="checkbox"
						value={cap.key}
						bind:group={selected}
						aria-disabled={fixed ? 'true' : undefined}
						onclick={(e) => {
							if (fixed) e.preventDefault();
						}}
					/>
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
		align-items: center;
		gap: var(--space-2);
		min-height: 44px;
		padding: var(--space-1) 0;
		cursor: pointer;
	}
	.cap:has(input[aria-disabled='true']) {
		cursor: default;
		color: var(--text-2);
	}
	/* The box is the kit's 24 px (tokens.css); 44 px row, box at the first line. */
	.cap input {
		flex: none;
		margin: 0;
	}
</style>
