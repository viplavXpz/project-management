<script lang="ts">
	/** The one "Apollo is not set up" line, with the next step. Admins get a link to Settings > Setup,
	 *  where the missing key is listed; the key itself is a server setting. */
	import { page } from '$app/state';
	import { mayOpenSetup, SETUP_PAGE } from '$lib/setup/setup';
	import type { Me } from '$lib/nav';

	const me = $derived(page.data.me as Me | undefined);
	const link = $derived(me ? mayOpenSetup(me) : false);
</script>

<span class="not-set-up" data-testid="apollo-not-set-up">
	Apollo is not set up. An Admin adds the Apollo key in
	{#if link}<a href={SETUP_PAGE}>Settings, Setup</a>{:else}Settings, Setup{/if}.
</span>

<style>
	.not-set-up {
		color: var(--text-2);
	}
</style>
