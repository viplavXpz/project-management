<script lang="ts">
	/** A message as its reader sees it: each `[words](address)` as the words, linked. The text
	 *  keeps its line breaks where the parent does (`white-space: pre-wrap`). */
	import { linkPieces } from './links';

	let { text }: { text: string } = $props();
</script>

{#each linkPieces(text) as p, i (i)}{#if 'text' in p}{p.text}{:else}<a href={p.address} title={p.address} target="_blank" rel="noopener noreferrer">{p.words}</a>{/if}{/each}
