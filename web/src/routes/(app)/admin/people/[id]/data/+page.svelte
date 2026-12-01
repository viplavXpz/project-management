<script lang="ts">
	import PersonData from '$lib/admin/PersonData.svelte';

	let { data } = $props();
</script>

<svelte:head>
	<title>Personal data · Xperienz</title>
</svelte:head>

<p><a href="/admin/people">← People</a></p>
<PersonData person={data.person} self={data.self} previewing={data.previewing} />
