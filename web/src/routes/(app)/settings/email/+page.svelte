<script lang="ts">
	import GoogleConnection from '$lib/sales/google/GoogleConnection.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
</script>

<svelte:head>
	<title>Email and calendar · Settings · Xperienz</title>
</svelte:head>

<PageHeader title="Email and calendar" />

<GoogleConnection />
