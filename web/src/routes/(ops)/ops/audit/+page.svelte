<script lang="ts">
	import { browser } from '$app/env';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import ScrollTextIcon from '@lucide/svelte/icons/scroll-text';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import { opsFetch } from '#lib/api/client.js';
	import { toastError, toastInfo } from '#lib/feedback.js';
	import { formatDate } from '#lib/format.js';
	import type { AuditEvent, ListResponse } from '#lib/types.js';

	let events = $state<AuditEvent[]>([]);
	let loading = $state(true);
	let error = $state<unknown>(null);

	async function load(signal?: AbortSignal, silent = false) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const response = await opsFetch<ListResponse<AuditEvent>>('/audit');
			events = response.data;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Audit refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load audit events');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	function refresh() {
		toastInfo('Refreshing audit log');
		void load();
	}

	$effect(() => {
		if (!browser) return;
		const controller = new AbortController();
		void load(controller.signal);
		return () => controller.abort();
	});
</script>

<PageHeader title="Audit log" description="Append-only operator and merchant audit history. Secrets and raw credentials are never recorded.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

{#if error}
	<ErrorAlert {error} title="Could not load audit events" retry={refresh} />
{/if}

<Panel title="Audit events" description="Newest first. Records are append-only; there are no edit or delete controls.">
	{#if loading}
		<div class="flex flex-col gap-2">{#each [1, 2, 3, 4, 5] as row (row)}<Skeleton class="h-10" />{/each}</div>
	{:else if events.length === 0}
		<Empty.Root>
			<Empty.Header>
				<Empty.Media variant="icon"><ScrollTextIcon /></Empty.Media>
				<Empty.Title>No audit events</Empty.Title>
				<Empty.Description>Operator fault controls, job replays, reconciliation actions and webhook replays appear here.</Empty.Description>
			</Empty.Header>
		</Empty.Root>
	{:else}
		<Table.Root>
			<Table.Header>
				<Table.Row>
					<Table.Head>Time</Table.Head>
					<Table.Head>Actor</Table.Head>
					<Table.Head>Action</Table.Head>
					<Table.Head>Resource</Table.Head>
					<Table.Head>Reason</Table.Head>
					<Table.Head>Metadata</Table.Head>
				</Table.Row>
			</Table.Header>
			<Table.Body>
				{#each events as event (event.id)}
					<Table.Row>
						<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(event.created_at)}</Table.Cell>
						<Table.Cell>
							<Badge variant="outline" class="border-border bg-card text-[0.65rem] font-mono">{event.actor_type}</Badge>
							<div class="font-mono text-[0.65rem] text-muted-foreground">{event.actor_id ?? '—'}</div>
						</Table.Cell>
						<Table.Cell class="font-mono text-xs">{event.action}</Table.Cell>
						<Table.Cell class="break-all font-mono text-[0.7rem]">{event.resource_type ?? '—'}<br />{event.resource_id ?? ''}</Table.Cell>
						<Table.Cell class="max-w-[12rem] truncate text-xs" title={event.reason ?? ''}>{event.reason || '—'}</Table.Cell>
						<Table.Cell class="max-w-[16rem] truncate font-mono text-[0.7rem] text-muted-foreground" title={JSON.stringify(event.metadata ?? {})}>{JSON.stringify(event.metadata ?? {})}</Table.Cell>
					</Table.Row>
				{/each}
			</Table.Body>
		</Table.Root>
	{/if}
</Panel>
