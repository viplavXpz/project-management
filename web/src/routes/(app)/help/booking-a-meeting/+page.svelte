<script lang="ts">
	import PageHeader from '$lib/ui/PageHeader.svelte';
</script>

<svelte:head><title>Booking a meeting · Xperienz</title></svelte:head>

<article class="doc" data-testid="help-booking">
	<PageHeader title="Booking a meeting" parent={{ label: 'Help', href: '/help' }} />
	<!-- A phone has no sidebar, and the offer there can be hidden (round 3, ux no. 10): link the page itself. -->
	<p>Meetings go on your own Google Calendar, so connect your Google account once first, on <a href="/settings/email">Email and calendar</a>.</p>
	<ol>
		<li>When the client agrees to meet, choose <strong>Meeting scheduled</strong> as what happened.</li>
		<li>Pick the meeting's day and time. A meeting needs the client's email: type it if the lead has none.</li>
		<li>Press <strong>Book meeting</strong>, choose who from the team joins, and press <strong>Book</strong>. The client gets the invitation with a Meet link.</li>
		<li>Copy the ready message to send on WhatsApp if you like, then press <strong>Save</strong>.</li>
	</ol>
	<p>The meeting then shows on the lead's page, where you can move or cancel it. Google tells everyone invited.</p>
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
