<!--
	Says a value of the draft was filled in by the helper (AI helper plan, Phase 3), while the draft
	still holds what the helper put there: once the person changes it, it is theirs.
-->
<script lang="ts">
	import type { DraftEditor } from './editor.svelte';

	let { editor, field }: { editor: DraftEditor; field: string } = $props();
</script>

{#if editor.filled(field)}
	<span class="mark" data-testid="helper-mark" data-field={field}>Helper<span class="sr-only">: filled in by the helper</span></span>
{/if}

<style>
	.mark {
		display: inline-block;
		justify-self: start;
		align-self: start;
		margin-inline-start: var(--space-2);
		padding: 0 var(--space-2);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-round);
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-strong);
		white-space: nowrap;
		vertical-align: middle;
	}
</style>
