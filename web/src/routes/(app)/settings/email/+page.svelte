<script lang="ts">
	import GoogleConnection from '$lib/sales/google/GoogleConnection.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
</script>

<svelte:head>
	<title>Email and calendar · Settings · Xperienz</title>
</svelte:head>

<div class="page">
	<PageHeader title="Email and calendar" meta="Needed for sales calls and meetings. Skip it if you do not work with leads." />

	<GoogleConnection />

	<section class="allows" aria-labelledby="allows-h" data-testid="google-allows">
		<h2 id="allows-h">What this allows</h2>
		<ul>
			<li>Reads mail to and from your leads, so it shows on the lead.</li>
			<li>Sends email from your own address.</li>
			<li>Adds meetings to your own calendar.</li>
		</ul>
		<p class="trust">You go to Google to sign in and come back here. We only look at mail with your leads, nothing else in your inbox. You can disconnect at any time.</p>
	</section>
</div>

<style>
	.page {
		display: grid;
		gap: var(--space-5);
		max-width: var(--read);
		margin: 0 auto;
		padding-bottom: var(--page-bottom, 0px);
	}
	.allows h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
		color: var(--text-strong);
	}
	.allows ul {
		margin: 0;
		padding-left: var(--space-5);
	}
	.trust {
		margin: var(--space-3) 0 0;
		color: var(--text-2);
	}
</style>
