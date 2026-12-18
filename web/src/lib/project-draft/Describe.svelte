<!--
	"Describe the project" (AI helper plan, Phase 3, the owner's Option C): the person describes the
	project in their own words and the helper fills in the page below; questions come back here, and
	the answer goes in the same box. The helper only fills in the draft: the person checks every
	value on the page and presses Create.
-->
<script lang="ts">
	import type { Describer } from './describer.svelte';

	let { describer, drafted = false }: { describer: Describer; /** The helper's draft is on the page: more words change it. */ drafted?: boolean } = $props();
</script>

<section class="describe" aria-labelledby="describe-h" data-testid="describe">
	<h2 id="describe-h">Describe the project</h2>
	<p class="quiet">{drafted ? 'Say what to change and the helper updates this page. What you don’t mention stays as it is.' : 'Optional. The helper fills in the page from what you write. You check it and press Create.'}</p>
	<form
		onsubmit={(e) => {
			e.preventDefault();
			void describer.send();
		}}
	>
		<label class="sr-only" for="describe-text">Describe the project</label>
		<textarea
			id="describe-text"
			class="input"
			rows="3"
			maxlength="4000"
			placeholder={drafted ? 'Move the delivery to 5 March and put Neha on lighting.' : '30 second product film for Kestrel Foods, deliver 26 Feb. Asha models it. Riya Shah is the client lead, riya@kestrel.example.'}
			bind:value={describer.text}
		></textarea>
		<button class="btn quiet small" type="submit" aria-disabled={describer.busy ? 'true' : undefined}>{describer.busy ? (drafted ? 'Updating' : 'Filling in') : drafted ? 'Update the draft' : 'Fill in the draft'}</button>
	</form>
	<div role="status" class="said">
		{#if describer.busy}
			<p class="quiet">The helper is {drafted ? 'updating' : 'filling in'} the draft. This can take up to half a minute.</p>
		{:else if describer.reply}
			<p class:bad={describer.failed} data-testid="describe-reply"><span class="who">Helper</span> {describer.reply}</p>
		{/if}
	</div>
</section>

<style>
	.describe {
		display: grid;
		gap: var(--space-2);
		max-width: 40rem;
		margin-bottom: var(--space-7);
	}
	h2 {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	form {
		display: grid;
		gap: var(--space-2);
		justify-items: start;
	}
	textarea {
		width: 100%;
	}
	.said p,
	.quiet {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.said p:not(.quiet) {
		color: var(--text-strong);
		white-space: pre-line;
	}
	.who {
		font-weight: 600;
		margin-inline-end: var(--space-1);
	}
	.bad {
		color: var(--danger);
	}
</style>
