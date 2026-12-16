<script lang="ts">
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { statusLabel, statusTone } from '#lib/format.js';
	import { cn } from '#lib/utils.js';

	let { status, class: className = '' }: { status: string; class?: string } = $props();

	const toneClass: Record<string, string> = {
		success: 'bg-success',
		pending: 'bg-warning',
		danger: 'bg-destructive',
		accent: 'bg-accent',
		neutral: 'bg-muted-foreground'
	};
</script>

<Badge variant="outline" class={cn('gap-1.5 border-border bg-card text-foreground', className)}>
	<span class={cn('size-1.5 rounded-full', toneClass[statusTone(status)])} aria-hidden="true"></span>
	{statusLabel(status)}
</Badge>
