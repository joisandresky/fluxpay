<script lang="ts">
	import { browser } from '$app/env';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Sheet from '#lib/components/ui/sheet/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import * as Alert from '#lib/components/ui/alert/index.js';
	import { Textarea } from '#lib/components/ui/textarea/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import ScaleIcon from '@lucide/svelte/icons/scale';
	import SearchCheckIcon from '@lucide/svelte/icons/search-check';
	import CheckCircle2Icon from '@lucide/svelte/icons/check-circle-2';
	import ArrowUpRightIcon from '@lucide/svelte/icons/arrow-up-right';
	import InfoIcon from '@lucide/svelte/icons/info';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import StatusBadge from '#lib/components/shared/StatusBadge.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import { opsFetch } from '#lib/api/client.js';
	import { toastError, toastInfo, toastSuccess } from '#lib/feedback.js';
	import { formatDate } from '#lib/format.js';
	import type { ApiEnvelope, ListResponse, ReconciliationCase } from '#lib/types.js';

	let cases = $state<ReconciliationCase[]>([]);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let selected = $state<ReconciliationCase | null>(null);
	let sheetOpen = $state(false);
	let rechecking = $state(false);
	let reason = $state('');
	let resolveError = $state<unknown>(null);
	let reasonError = $state<string | null>(null);
	let resolving = $state(false);

	async function load(signal?: AbortSignal, silent = false) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const response = await opsFetch<ListResponse<ReconciliationCase>>('/reconciliation');
			cases = response.data;
			if (selected) {
				const fresh = cases.find((item) => item.id === selected?.id);
				if (fresh) selected = fresh;
			}
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Case refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load reconciliation cases');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	function openCase(item: ReconciliationCase) {
		selected = item;
		reason = '';
		reasonError = null;
		resolveError = null;
		sheetOpen = true;
	}

	async function recheck() {
		if (!selected || rechecking) return;
		rechecking = true;
		try {
			const response = await opsFetch<ApiEnvelope<ReconciliationCase>>(
				`/reconciliation/${encodeURIComponent(selected.id)}/recheck`,
				{ method: 'POST' }
			);
			selected = response.data;
			toastSuccess('Case rechecked', 'Fresh provider evidence was recorded in the case.');
			await load(undefined, true);
			if (selected) {
				const fresh = cases.find((item) => item.id === selected?.id);
				if (fresh) selected = fresh;
			}
		} catch (err) {
			toastError(err, 'Could not recheck case');
		} finally {
			rechecking = false;
		}
	}

	async function resolveCase(event: SubmitEvent) {
		event.preventDefault();
		if (!selected || resolving) return;
		reasonError = null;
		resolveError = null;
		const trimmed = reason.trim();
		if (!trimmed) {
			reasonError = 'A reasoned resolution is required.';
			return;
		}
		if (trimmed.length > 1000) {
			reasonError = 'Reason must be 1000 characters or fewer.';
			return;
		}
		resolving = true;
		try {
			const response = await opsFetch<ApiEnvelope<ReconciliationCase>>(
				`/reconciliation/${encodeURIComponent(selected.id)}/resolve`,
				{ method: 'POST', body: { reason: trimmed } }
			);
			selected = response.data;
			toastSuccess('Case resolved', 'Resolution and audit record saved. No money state or journal was changed.');
			reason = '';
			await load(undefined, true);
		} catch (err) {
			resolveError = err;
			toastError(err, 'Could not resolve case');
		} finally {
			resolving = false;
		}
	}

	function refresh() {
		toastInfo('Refreshing reconciliation cases');
		void load();
	}

	$effect(() => {
		if (!browser) return;
		const controller = new AbortController();
		void load(controller.signal);
		return () => controller.abort();
	});
</script>

<PageHeader title="Reconciliation" description="Discrepancy cases from provider reports, inbox conflicts and ledger projection checks.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

<Alert.Root>
	<InfoIcon />
	<Alert.Title>Evidence-only review</Alert.Title>
	<Alert.Description>Operators can inspect evidence, refresh provider state, or record a reasoned resolution. There is no control to force payment success or edit the ledger.</Alert.Description>
</Alert.Root>

{#if error}
	<ErrorAlert {error} title="Could not load reconciliation cases" retry={refresh} />
{/if}

<Panel title="Cases" description="Cases keep a stable case key so repeated scans update evidence without creating duplicates.">
	{#if loading}
		<div class="flex flex-col gap-2">{#each [1, 2, 3, 4] as row (row)}<Skeleton class="h-11" />{/each}</div>
	{:else if cases.length === 0}
		<Empty.Root>
			<Empty.Header>
				<Empty.Media variant="icon"><ScaleIcon /></Empty.Media>
				<Empty.Title>No reconciliation cases</Empty.Title>
				<Empty.Description>Provider reports, inbox payloads and ledger projections are currently consistent.</Empty.Description>
			</Empty.Header>
		</Empty.Root>
	{:else}
		<Table.Root>
			<Table.Header>
				<Table.Row>
					<Table.Head>Case</Table.Head>
					<Table.Head>Type</Table.Head>
					<Table.Head>Severity</Table.Head>
					<Table.Head>Status</Table.Head>
					<Table.Head>Provider</Table.Head>
					<Table.Head>Entity</Table.Head>
					<Table.Head>Created</Table.Head>
					<Table.Head class="w-16 text-right">Open</Table.Head>
				</Table.Row>
			</Table.Header>
			<Table.Body>
				{#each cases as item (item.id)}
					<Table.Row class="hover:bg-muted/60">
						<Table.Cell class="font-mono text-xs">{item.case_key}</Table.Cell>
						<Table.Cell class="font-mono text-[0.7rem]">{item.case_type}</Table.Cell>
						<Table.Cell>
							<Badge variant={item.severity === 'HIGH' ? 'destructive' : 'secondary'} class="border border-border">{item.severity}</Badge>
						</Table.Cell>
						<Table.Cell><StatusBadge status={item.status} /></Table.Cell>
						<Table.Cell class="text-xs">{item.provider_id ?? '—'}</Table.Cell>
						<Table.Cell class="break-all font-mono text-[0.7rem]">{item.entity_id ?? '—'}</Table.Cell>
						<Table.Cell class="font-mono text-xs text-muted-foreground">{formatDate(item.created_at)}</Table.Cell>
						<Table.Cell class="text-right">
							<Button variant="ghost" size="icon-sm" onclick={() => openCase(item)} aria-label={`Open case ${item.case_key}`}><ArrowUpRightIcon /></Button>
						</Table.Cell>
					</Table.Row>
				{/each}
			</Table.Body>
		</Table.Root>
	{/if}
</Panel>

<Sheet.Root bind:open={sheetOpen}>
	<Sheet.Content side="right" class="w-full overflow-y-auto border-l-2 border-border sm:max-w-2xl">
		<Sheet.Header>
			<Sheet.Title class="font-display text-lg">Reconciliation case</Sheet.Title>
			<Sheet.Description>Evidence and operator actions for the selected discrepancy.</Sheet.Description>
		</Sheet.Header>
		<div class="flex flex-col gap-4 px-4 pb-6">
			{#if selected}
				<div class="flex flex-wrap items-center justify-between gap-2">
					<span class="font-mono text-sm font-semibold">{selected.case_key}</span>
					<StatusBadge status={selected.status} />
				</div>
				<dl class="grid grid-cols-[8rem_1fr] gap-x-3 gap-y-2 text-sm">
					<dt class="text-muted-foreground">Type</dt>
					<dd class="font-mono text-xs">{selected.case_type}</dd>
					<dt class="text-muted-foreground">Severity</dt>
					<dd>{selected.severity}</dd>
					<dt class="text-muted-foreground">Provider</dt>
					<dd class="font-mono text-xs">{selected.provider_id ?? '—'}</dd>
					<dt class="text-muted-foreground">Entity</dt>
					<dd class="break-all font-mono text-xs">{selected.entity_type ?? '—'} {selected.entity_id ?? ''}</dd>
					<dt class="text-muted-foreground">Created</dt>
					<dd class="font-mono text-xs">{formatDate(selected.created_at)}</dd>
					<dt class="text-muted-foreground">Last checked</dt>
					<dd class="font-mono text-xs">{formatDate(selected.last_checked_at)}</dd>
					{#if selected.resolved_at}
						<dt class="text-muted-foreground">Resolved</dt>
						<dd class="font-mono text-xs">{formatDate(selected.resolved_at)} by {selected.resolved_by ?? '—'}</dd>
						<dt class="text-muted-foreground">Resolution</dt>
						<dd class="text-sm">{selected.resolution_reason}</dd>
					{/if}
				</dl>

				<div>
					<h3 class="mb-2 font-display text-sm font-bold">Evidence</h3>
					<pre class="max-h-72 max-w-full overflow-auto rounded border-2 border-border bg-muted p-3 font-mono text-xs whitespace-pre-wrap">{JSON.stringify(selected.evidence, null, 2)}</pre>
				</div>

				{#if selected.status !== 'RESOLVED'}
					<div class="flex flex-wrap gap-2">
						<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={recheck} disabled={rechecking}>
							{#if rechecking}<Spinner data-icon="inline-start" />{:else}<SearchCheckIcon data-icon="inline-start" />{/if}
							Recheck provider state
						</Button>
					</div>

					{#if resolveError}<ErrorAlert error={resolveError} title="Could not resolve case" />{/if}
					<form onsubmit={resolveCase} class="flex flex-col gap-3" novalidate>
						<Field.Field data-invalid={reasonError ? 'true' : undefined}>
							<Field.FieldLabel for="resolve-reason">Resolution reason</Field.FieldLabel>
							<Textarea id="resolve-reason" bind:value={reason} aria-invalid={reasonError ? 'true' : undefined} placeholder="Explain the evidence-backed resolution" rows={3} />
							{#if reasonError}
								<Field.FieldDescription>{reasonError}</Field.FieldDescription>
							{:else}
								<Field.FieldDescription>Resolution records the reason and actor. It does not post journals or change payment success.</Field.FieldDescription>
							{/if}
						</Field.Field>
						<Button type="submit" disabled={resolving} class="w-fit border-2 border-border shadow-brutal-sm">
							{#if resolving}<Spinner data-icon="inline-start" />{:else}<CheckCircle2Icon data-icon="inline-start" />{/if}
							Resolve case
						</Button>
					</form>
				{:else}
					<div class="rounded border-2 border-border bg-success/15 p-3 text-sm">
						This case is resolved. Resolution is recorded in the append-only audit log.
					</div>
				{/if}
			{/if}
		</div>
	</Sheet.Content>
</Sheet.Root>
