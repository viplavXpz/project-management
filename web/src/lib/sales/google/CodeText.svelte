<script lang="ts">
	/** A template's text to read, its codes as the same chips the editor shows ("First name").
	 *  `links` (email only): a link shows as its underlined words, not clickable (it sits in a
	 *  row that opens). */
	import { linkPieces } from './links';
	import { CODE_LABEL, EMAIL_CODE_NAMES, pieces } from './template-codes';

	let { text, codes = EMAIL_CODE_NAMES, links = false }: { text: string; codes?: readonly string[]; links?: boolean } = $props();
</script>

{#snippet coded(words: string)}{#each pieces(words, codes) as p, i (i)}{#if 'text' in p}{p.text}{:else}<span class="code-chip">{CODE_LABEL[p.code]}</span>{/if}{/each}{/snippet}

{#if links}{#each linkPieces(text) as l, i (i)}{#if 'text' in l}{@render coded(l.text)}{:else}<span class="link">{@render coded(l.words)}</span>{/if}{/each}{:else}{@render coded(text)}{/if}

<style>
	.link {
		text-decoration: underline;
	}
	.code-chip {
		display: inline-block;
		padding: 0 var(--space-1);
		background: var(--surface-3);
		color: var(--text-strong);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-s);
		font: var(--t-tiny);
		line-height: 1.4;
		white-space: nowrap;
	}
</style>
