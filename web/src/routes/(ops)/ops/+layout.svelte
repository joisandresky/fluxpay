<script lang="ts">
	import { page } from '$app/state';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import LogOutIcon from '@lucide/svelte/icons/log-out';
	import ShieldIcon from '@lucide/svelte/icons/shield';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();

	const links = [
		{ href: '/ops/providers', label: 'Providers' },
		{ href: '/ops/jobs', label: 'Jobs' },
		{ href: '/ops/reconciliation', label: 'Reconciliation' },
		{ href: '/ops/audit', label: 'Audit' }
	];

	function isActive(href: string): boolean {
		return page.url.pathname === href || page.url.pathname.startsWith(`${href}/`);
	}
</script>

<a href="#ops-content" class="sr-only focus:not-sr-only focus:fixed focus:left-3 focus:top-3 focus:rounded focus:border-2 focus:border-border focus:bg-card focus:px-3 focus:py-2">
	Skip to content
</a>
<div class="min-h-svh bg-background">
	<header class="border-b-2 border-border bg-card">
		<div class="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-3 px-4 py-3 sm:px-6">
			<div class="flex items-center gap-2">
				<span class="flex size-8 items-center justify-center rounded border-2 border-border bg-accent text-accent-foreground shadow-brutal-sm"><ShieldIcon class="size-4" /></span>
				<div>
					<div class="font-display text-sm font-bold leading-none">FluxPay Ops</div>
					<div class="text-[0.65rem] text-muted-foreground">Operator console</div>
				</div>
				<Badge variant="outline" class="border-border bg-warning/40 text-[0.65rem]">Sandbox tools</Badge>
			</div>
			<nav class="flex flex-wrap items-center gap-1" aria-label="Operator console">
				{#each links as link (link.href)}
					<a
						href={link.href}
						class="rounded border-2 px-2.5 py-1 text-xs font-semibold transition-colors {isActive(link.href) ? 'border-border bg-primary text-primary-foreground shadow-brutal-sm' : 'border-transparent hover:border-border hover:bg-muted'}"
						aria-current={isActive(link.href) ? 'page' : undefined}
					>
						{link.label}
					</a>
				{/each}
				<form method="POST" action="/ops/login?/logout" class="ml-1">
					<Button type="submit" variant="outline" size="sm" class="border-2 border-border shadow-brutal-sm">
						<LogOutIcon data-icon="inline-start" />Exit
					</Button>
				</form>
			</nav>
		</div>
	</header>
	<div class="border-b-2 border-border bg-warning px-4 py-1.5 text-center text-xs font-semibold text-warning-foreground" role="note">
		Operator actions configure sandbox faults and review cases. They never overwrite money state or edit the ledger.
	</div>
	<main id="ops-content" class="mx-auto flex w-full max-w-6xl flex-col gap-5 px-4 py-5 sm:px-6">
		{@render children()}
	</main>
</div>
