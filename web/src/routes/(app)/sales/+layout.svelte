<script lang="ts">
	/**
	 * The sales area (contract C6). Its pages are reached from the sidebar's Sales and Sales team
	 * groups (UI redesign Part 1); the gate is the layout's load. The pieces that live across
	 * pages — the phone dock (lane C), call-back reminders (lane B), the wrap-up card (lane A) and
	 * the Inbox's watcher (R16) — are mounted in the signed-in layout, so leaving the sales area
	 * mid-call keeps the call (review P7).
	 */
	let { children } = $props();
</script>

{@render children()}
