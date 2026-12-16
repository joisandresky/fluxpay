<script lang="ts">
	import * as Dialog from '#lib/components/ui/dialog/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import CopyButton from './CopyButton.svelte';

	let {
		open = $bindable(false),
		title,
		description,
		secret,
		label = 'Secret'
	}: {
		open?: boolean;
		title: string;
		description?: string;
		secret: string;
		label?: string;
	} = $props();
</script>

<Dialog.Root bind:open>
	<Dialog.Content class="border-2 border-border shadow-brutal-lg sm:max-w-lg">
		<Dialog.Header>
			<Dialog.Title class="font-display text-lg">{title}</Dialog.Title>
			{#if description}<Dialog.Description>{description}</Dialog.Description>{/if}
		</Dialog.Header>
		<div class="flex flex-col gap-3">
			<div class="flex items-start gap-2 rounded border-2 border-border bg-warning/40 p-3 text-sm">
				<TriangleAlertIcon class="mt-0.5 size-4 shrink-0" />
				<span>Copy this {label.toLowerCase()} now. It will not be shown again after closing or refreshing.</span>
			</div>
			<div class="flex items-center gap-2 rounded border-2 border-border bg-muted p-2">
				<code class="min-w-0 flex-1 break-all font-mono text-xs">{secret}</code>
				<CopyButton value={secret} label={`Copy ${label.toLowerCase()}`} showLabel />
			</div>
		</div>
		<Dialog.Footer>
			<Button class="border-2 border-border shadow-brutal-sm" onclick={() => (open = false)}>I have saved it</Button>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
