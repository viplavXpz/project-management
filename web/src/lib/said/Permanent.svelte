<!-- Before a client's decision is written down: it stays, and how a mistake is put
     right. (FormMessage links the help document when the hourly limit refuses a recording.) -->
<script lang="ts">
	let { reader = 'The client' }: { reader?: string } = $props();
</script>

<p data-testid="record-permanent">
	{reader} sees this. It can't be undone. To correct it, record a new answer: both stay in the history.
</p>

<style>
	p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
</style>
