<!-- Before a client's decision is written down: it stays, and how a mistake is put
     right. (FormMessage links the help document when the hourly limit refuses a recording.)
     `part` splits it for a dialog with a sticky foot (UI audit 24 Dec, round 3, 13): `short` (who
     sees it, and that it can't be undone) stays with the buttons, `rest` (how to correct it) reads
     with the form. The default says it all in one line. -->
<script lang="ts">
	let { reader = 'The client', nobody = false, part = 'all' }: {
		reader?: string;
		/** UX 10.8: nobody at the client can sign in yet: say so, not "they see this". */
		nobody?: boolean;
		part?: 'all' | 'short' | 'rest';
	} = $props();
</script>

<p data-testid={part === 'all' ? 'record-permanent' : undefined} data-part={part === 'all' ? undefined : part}>
	{#if part !== 'rest'}
		{#if nobody}Nobody at {reader} can sign in yet; once someone does, they see this in the history.{:else}{reader} sees this.{/if}
		It can't be undone.
	{/if}
	{#if part !== 'short'}To correct it, record a new answer: both stay in the history.{/if}
</p>

<style>
	p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
