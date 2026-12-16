<script lang="ts">
	import type { Snippet } from 'svelte';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import * as Alert from '#lib/components/ui/alert/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { ApiError, describeError } from '#lib/api/errors.js';
	import CopyButton from './CopyButton.svelte';

	let {
		error,
		title = 'Something went wrong',
		retry,
		class: className = ''
	}: {
		error: unknown;
		title?: string;
		retry?: () => void;
		class?: string;
	} = $props();

	const isApi = $derived(error instanceof ApiError);
	const message = $derived(describeError(error));
	const code = $derived(error instanceof ApiError ? error.code : null);
	const requestId = $derived(error instanceof ApiError ? error.requestId : null);
	let detailsOpen = $state(false);
</script>

<Alert.Root variant="destructive" class={className}>
	<TriangleAlertIcon />
	<Alert.Title>{title}</Alert.Title>
	<Alert.Description>
		<span>{message}</span>
		{#if code || requestId}
			<div class="mt-1 flex flex-wrap items-center gap-2 font-mono text-xs text-muted-foreground">
				{#if code}<span>{code}</span>{/if}
				{#if requestId}
					<span>request {requestId}</span>
					<CopyButton value={requestId} label="Copy request ID" />
				{/if}
				<Button variant="link" size="xs" class="h-auto px-0 text-xs" onclick={() => (detailsOpen = !detailsOpen)}>
					{detailsOpen ? 'Hide details' : 'Details'}
				</Button>
			</div>
			{#if detailsOpen}
				<pre class="mt-2 max-w-full overflow-x-auto rounded border border-border bg-muted p-2 text-xs whitespace-pre-wrap">{JSON.stringify({ code, message, request_id: requestId }, null, 2)}</pre>
			{/if}
		{/if}
		{#if retry}
			<div class="mt-2">
				<Button variant="outline" size="sm" onclick={retry}>Try again</Button>
			</div>
		{/if}
	</Alert.Description>
</Alert.Root>
