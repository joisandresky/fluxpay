<script lang="ts">
	import type { Snippet } from 'svelte';
	import * as Card from '#lib/components/ui/card/index.js';
	import { cn } from '#lib/utils.js';

	let {
		title,
		description,
		actions,
		children,
		class: className = '',
		contentClass = ''
	}: {
		title?: string;
		description?: string;
		actions?: Snippet;
		children?: Snippet;
		class?: string;
		contentClass?: string;
	} = $props();
</script>

<Card.Root class={cn('nb-card', className)}>
	{#if title || description || actions}
		<Card.Header>
			<div class="flex flex-wrap items-start justify-between gap-3">
				<div class="min-w-0">
					{#if title}<Card.Title class="font-display text-base font-bold tracking-tight">{title}</Card.Title>{/if}
					{#if description}<Card.Description class="text-muted-foreground">{description}</Card.Description>{/if}
				</div>
				{#if actions}{@render actions()}{/if}
			</div>
		</Card.Header>
	{/if}
	<Card.Content class={contentClass}>{@render children?.()}</Card.Content>
</Card.Root>
