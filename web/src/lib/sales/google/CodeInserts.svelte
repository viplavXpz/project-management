<script lang="ts">
	/** The row of insert chips under a template editor ("First name", "Company", "My name"); one
	 *  row for email and WhatsApp templates (UI review 2.3). */
	let {
		codes,
		label,
		oninsert
	}: {
		codes: readonly { label: string; code: string }[];
		/** The group's name for screen readers ("Insert into Intro"). */
		label: string;
		oninsert: (code: string) => void;
	} = $props();
</script>

<div class="inserts" role="group" aria-label={label}>
	<span class="lbl" aria-hidden="true">Insert:</span>
	{#each codes as c (c.code)}
		<!-- mousedown keeps the caret in the editor, so the chip lands where it was. -->
		<button type="button" class="btn quiet small" onmousedown={(e) => e.preventDefault()} onclick={() => oninsert(c.code)} data-testid="insert-{c.label.toLowerCase().replace(/\s+/g, '-')}"><span aria-hidden="true">+&nbsp;</span>{c.label}</button>
	{/each}
</div>

<style>
	.inserts {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.lbl {
		color: var(--text-2);
		font: var(--t-label);
	}
</style>
