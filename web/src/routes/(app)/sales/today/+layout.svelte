<script lang="ts">
	// Today is drawn afresh for each person looked at (`?rep=`), so the queue's rows, the view and
	// "new leads added" never carry over from one day to another.
	import { page } from '$app/state';

	let { children } = $props();
</script>

{#key page.url.searchParams.get('rep') ?? ''}
	{@render children()}
{/key}
