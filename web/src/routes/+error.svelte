<script lang="ts">
	import { page } from '$app/state';
	import { Button } from '#lib/components/ui/button/index.js';
</script>

<main class="flex min-h-svh items-center justify-center bg-background px-4">
	<div class="flex w-full max-w-md flex-col gap-4 rounded-lg border-2 border-border bg-card p-6 shadow-brutal">
		<p class="font-mono text-xs font-semibold uppercase tracking-wide text-muted-foreground">HTTP {page.status}</p>
		<h1 class="font-display text-2xl font-bold">Something went wrong</h1>
		<p class="text-sm text-muted-foreground">{page.error?.message ?? 'The page could not be loaded.'}</p>
		<div class="flex flex-wrap gap-2">
			<Button href="/dashboard" class="border-2 border-border shadow-brutal-sm">Back to dashboard</Button>
			<Button variant="outline" href="/login" class="border-2 border-border shadow-brutal-sm">Sign in</Button>
		</div>
	</div>
</main>
