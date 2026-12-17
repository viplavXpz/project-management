<script lang="ts">
	import PersonData from '$lib/admin/PersonData.svelte';

	let { data } = $props();
</script>

<svelte:head>
	<title>{data.person.display_name} · Staff · Settings · Xperienz</title>
</svelte:head>

<PersonData person={data.person} who={data.who} self={data.self} previewing={data.previewing} />
