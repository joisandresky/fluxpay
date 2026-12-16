<script lang="ts">
	import { browser } from '$app/env';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Tabs from '#lib/components/ui/tabs/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import RotateCwIcon from '@lucide/svelte/icons/rotate-cw';
	import ListIcon from '@lucide/svelte/icons/list';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import StatusBadge from '#lib/components/shared/StatusBadge.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import ConfirmDialog from '#lib/components/shared/ConfirmDialog.svelte';
	import { opsFetch } from '#lib/api/client.js';
	import { toastError, toastInfo, toastSuccess } from '#lib/feedback.js';
	import { formatDate } from '#lib/format.js';
	import type { ApiEnvelope, OpsJobs } from '#lib/types.js';

	let data = $state<OpsJobs | null>(null);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let tab = $state('provider');
	let replayTarget = $state<string | null>(null);
	let replayLabel = $state('');
	let replayOpen = $state(false);
	let replaying = $state(false);

	async function load(signal?: AbortSignal, silent = false) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const response = await opsFetch<ApiEnvelope<OpsJobs>>('/jobs');
			data = response.data;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Job refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load jobs');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	function askReplay(id: string, label: string) {
		replayTarget = id;
		replayLabel = label;
		replayOpen = true;
	}

	async function confirmReplay() {
		if (!replayTarget || replaying) return;
		replaying = true;
		try {
			await opsFetch(`/jobs/${encodeURIComponent(replayTarget)}/replay`, { method: 'POST' });
			toastSuccess('Replay queued', `Logical ID ${replayTarget} keeps its original operation reference.`);
			replayOpen = false;
			replayTarget = null;
			await load(undefined, true);
		} catch (err) {
			toastError(err, 'Could not replay job');
		} finally {
			replaying = false;
		}
	}

	function refresh() {
		toastInfo('Refreshing jobs');
		void load();
	}

	$effect(() => {
		if (!browser) return;
		const controller = new AbortController();
		void load(controller.signal);
		return () => controller.abort();
	});
</script>

<PageHeader title="Jobs" description="Provider operation queue and durable event jobs. Replay is safe: it keeps logical IDs and relies on guarded idempotency.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

{#if error}
	<ErrorAlert {error} title="Could not load jobs" retry={refresh} />
{/if}

<Tabs.Root bind:value={tab}>
	<Tabs.List class="w-fit rounded border-2 border-border bg-card p-1 shadow-brutal-sm">
		<Tabs.Trigger value="provider">Provider jobs ({data?.provider_jobs.length ?? 0})</Tabs.Trigger>
		<Tabs.Trigger value="durable">Durable jobs ({data?.jobs.length ?? 0})</Tabs.Trigger>
	</Tabs.List>
	<Tabs.Content value="provider" class="mt-4">
		<Panel title="Provider operations" description="Leases fence stale workers; inquiry and callbacks share one confirmation pipeline.">
			{#if loading}
				<div class="flex flex-col gap-2">{#each [1, 2, 3] as row (row)}<Skeleton class="h-10" />{/each}</div>
			{:else if !data || data.provider_jobs.length === 0}
				<Empty.Root>
					<Empty.Header>
						<Empty.Media variant="icon"><ListIcon /></Empty.Media>
						<Empty.Title>No provider jobs</Empty.Title>
						<Empty.Description>Jobs appear when checkout confirmation, refund, settlement or payout enqueue a provider operation.</Empty.Description>
					</Empty.Header>
				</Empty.Root>
			{:else}
				<Table.Root>
					<Table.Header>
						<Table.Row>
							<Table.Head>Operation</Table.Head>
							<Table.Head>Provider</Table.Head>
							<Table.Head>Type</Table.Head>
							<Table.Head>Op status</Table.Head>
							<Table.Head>Job state</Table.Head>
							<Table.Head class="text-right">Attempts</Table.Head>
							<Table.Head>Available</Table.Head>
							<Table.Head class="text-right">Action</Table.Head>
						</Table.Row>
					</Table.Header>
					<Table.Body>
						{#each data.provider_jobs as job (job.operation_id)}
							<Table.Row>
								<Table.Cell class="font-mono text-xs">{job.operation_id}</Table.Cell>
								<Table.Cell class="text-xs">{job.provider_id}</Table.Cell>
								<Table.Cell class="font-mono text-xs">{job.operation_type ?? '—'}</Table.Cell>
								<Table.Cell><StatusBadge status={job.operation_status} /></Table.Cell>
								<Table.Cell><StatusBadge status={job.state} /></Table.Cell>
								<Table.Cell class="text-right font-mono text-xs">{job.attempts}</Table.Cell>
								<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(job.available_at)}</Table.Cell>
								<Table.Cell class="text-right">
									<Button variant="outline" size="sm" class="border-2 border-border" onclick={() => askReplay(job.operation_id, `provider job ${job.operation_id}`)}>
										<RotateCwIcon data-icon="inline-start" />Replay
									</Button>
								</Table.Cell>
							</Table.Row>
						{/each}
					</Table.Body>
				</Table.Root>
			{/if}
		</Panel>
	</Tabs.Content>
	<Tabs.Content value="durable" class="mt-4">
		<Panel title="Durable jobs" description="Inbox apply, outbox fan-out and webhook delivery work queue with retry/dead-letter states.">
			{#if loading}
				<div class="flex flex-col gap-2">{#each [1, 2, 3] as row (row)}<Skeleton class="h-10" />{/each}</div>
			{:else if !data || data.jobs.length === 0}
				<Empty.Root>
					<Empty.Header>
						<Empty.Media variant="icon"><ListIcon /></Empty.Media>
						<Empty.Title>No durable jobs</Empty.Title>
						<Empty.Description>Durable jobs appear for inbox apply, outbox fan-out and webhook delivery.</Empty.Description>
					</Empty.Header>
				</Empty.Root>
			{:else}
				<Table.Root>
					<Table.Header>
						<Table.Row>
							<Table.Head>Job</Table.Head>
							<Table.Head>Kind</Table.Head>
							<Table.Head>Logical ID</Table.Head>
							<Table.Head>State</Table.Head>
							<Table.Head class="text-right">Attempts</Table.Head>
							<Table.Head>Available</Table.Head>
							<Table.Head>Last error</Table.Head>
							<Table.Head class="text-right">Action</Table.Head>
						</Table.Row>
					</Table.Header>
					<Table.Body>
						{#each data.jobs as job (job.id)}
							<Table.Row>
								<Table.Cell class="font-mono text-xs">{job.id}</Table.Cell>
								<Table.Cell class="font-mono text-xs">{job.kind}</Table.Cell>
								<Table.Cell class="break-all font-mono text-xs">{job.logical_id}</Table.Cell>
								<Table.Cell><StatusBadge status={job.state} /></Table.Cell>
								<Table.Cell class="text-right font-mono text-xs">{job.attempts}</Table.Cell>
								<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(job.available_at)}</Table.Cell>
								<Table.Cell class="max-w-[14rem] truncate text-xs text-muted-foreground" title={job.last_error ?? ''}>{job.last_error || '—'}</Table.Cell>
								<Table.Cell class="text-right">
									<Button variant="outline" size="sm" class="border-2 border-border" onclick={() => askReplay(job.id, `durable job ${job.id}`)}>
										<RotateCwIcon data-icon="inline-start" />Replay
									</Button>
								</Table.Cell>
							</Table.Row>
						{/each}
					</Table.Body>
				</Table.Root>
			{/if}
		</Panel>
	</Tabs.Content>
</Tabs.Root>

<ConfirmDialog
	bind:open={replayOpen}
	title="Replay job?"
	description={`${replayLabel} will be reset to READY with attempts cleared. Logical operation and event IDs stay unchanged; financial handlers remain idempotent.`}
	confirmLabel="Queue replay"
	cancelLabel="Cancel"
	pending={replaying}
	onConfirm={confirmReplay}
/>
