<script lang="ts">
	import PageHeader from '$lib/ui/PageHeader.svelte';
</script>

<svelte:head><title>Calling a lead · Xperienz</title></svelte:head>

<article class="doc" data-testid="help-calling">
	<PageHeader title="Calling a lead" parent={{ label: 'Help', href: '/help' }} />
	<ol>
		<li>Open <strong>Today</strong>. It lists who to call now, in order: replies first, then the leads waiting on a call-back, then new leads.</li>
		<li>Press <strong>Open first lead</strong>, or the call button on a lead's row.</li>
		<li>
			On the lead's page, read <strong>Before you call</strong>: the next action, the last call, the last note and the company. Then press
			<strong>Call from my phone</strong> (Alt+C on a laptop).
		</li>
		<li>Dial the number shown on your own phone. When the call ends, say how it went on the same page.</li>
	</ol>
	<p>If you pressed Call but did not dial, press <strong>Didn't call</strong>: nothing is logged.</p>
	<p>Next: <a href="/help/logging-a-call">Logging how the call went</a>.</p>
</article>

<style>
	/* One article layout, as the other help pages. */
	.doc {
		max-width: 46rem;
		line-height: 1.55;
	}
	ol {
		display: grid;
		gap: var(--space-2);
		padding-left: var(--space-5);
	}
</style>
