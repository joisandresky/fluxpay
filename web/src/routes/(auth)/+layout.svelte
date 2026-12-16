<script lang="ts">
	import type { LayoutProps } from './$types';
	let { children }: LayoutProps = $props();
</script>

<main class="flex min-h-svh items-center justify-center bg-background px-4 py-10">
	<div class="flex w-full max-w-md flex-col gap-5">
		<div class="flex items-center justify-between gap-3">
			<h1 class="font-display text-xl font-bold tracking-tight"><a href="/login">FluxPay</a></h1>
			<span class="rounded-full border-2 border-border bg-warning px-3 py-1 text-xs font-bold text-warning-foreground shadow-brutal-sm">
				Sandbox · simulated money
			</span>
		</div>
		{@render children()}
	</div>
</main>
