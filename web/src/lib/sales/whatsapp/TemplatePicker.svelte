<script lang="ts">
	/**
	 * The approved templates a rep may send. Outside the 24 hours this is the only way to write;
	 * inside them it sits behind "Send a template instead". Each row shows the message as it will
	 * be sent, filled in for this person and signed by the rep (review 6.3); the raw text with its
	 * codes only when the server did not fill it. Only the template being sent says "Sending…"
	 * (owner, 17 Dec); the others stay ready.
	 */
	import CodeText from '../google/CodeText.svelte';
	import { WHATSAPP_CODE_NAMES } from '../google/template-codes';
	import { templateButton } from './composer';
	import { FIELD_LABEL } from './settings';
	import type { WaTemplate } from './types';

	let {
		templates,
		sending = [],
		onpick
	}: {
		templates: WaTemplate[];
		/** The names of the templates being sent (held for Undo, or on their way). */
		sending?: readonly string[];
		onpick: (name: string) => void;
	} = $props();
</script>

<div class="picker" data-testid="wa-templates">
	{#if templates.length === 0}
		<p class="muted">There are no templates yet. Ask the sales manager to add one.</p>
	{/if}
	<ul>
		{#each templates as t (t.name)}
			{@const b = templateButton(t.name, sending)}
			<li>
				<div class="what">
					<strong>{t.label}</strong>
					{#if t.filled}
						<p class="preview" data-testid="wa-template-filled">{t.filled}</p>
					{:else}
						{#if t.preview}<p class="preview"><CodeText text={t.preview} codes={WHATSAPP_CODE_NAMES} /></p>{/if}
						{#if t.params.length}<p class="fills">Filled with: {t.params.map((p) => FIELD_LABEL[p] ?? p).join(', ')}</p>{/if}
					{/if}
				</div>
				<button type="button" class="btn quiet" disabled={b.disabled} aria-label={`Send the ${t.label} template`} onclick={() => onpick(t.name)} data-testid="wa-template-send">
					{b.label}
				</button>
			</li>
		{/each}
	</ul>
</div>

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-2);
	}
	li {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	.what {
		min-width: 0;
	}
	.preview,
	.fills {
		margin: var(--space-1) 0 0;
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.fills {
		font: var(--t-tiny);
	}
</style>
