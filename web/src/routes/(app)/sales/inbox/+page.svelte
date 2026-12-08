<script lang="ts">
	// Owner: lane D. Laid by the foundation (contract C6).
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
</script>

<svelte:head><title>Inbox · Sales</title></svelte:head>

<PageHeader title="Inbox" />
<EmptyState line="Coming soon." testid="sales-coming-soon" />
