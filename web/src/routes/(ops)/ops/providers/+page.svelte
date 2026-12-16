<script lang="ts">
	import { browser } from '$app/env';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Field from '#lib/components/ui/field/index.js';
	import * as Alert from '#lib/components/ui/alert/index.js';
	import * as Select from '#lib/components/ui/select/index.js';
	import { Input } from '#lib/components/ui/input/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import RouteIcon from '@lucide/svelte/icons/route';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
	import WrenchIcon from '@lucide/svelte/icons/wrench';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import { opsFetch } from '#lib/api/client.js';
	import { toastError, toastInfo, toastSuccess } from '#lib/feedback.js';
	import type { ApiEnvelope, OpsProviders } from '#lib/types.js';

	const scenarios = [
		'OUTAGE',
		'LOST_RESPONSE',
		'DECLINE',
		'FAIL_OPERATION',
		'MISSING_CALLBACK',
		'DUPLICATE_CALLBACK',
		'DELAY'
	];

	let providers = $state<OpsProviders | null>(null);
	let loading = $state(true);
	let error = $state<unknown>(null);
	let providerId = $state('');
	let scenario = $state('LOST_RESPONSE');
	let operationId = $state('');
	let count = $state('1');
	let delayMs = $state('');
	let submitting = $state(false);
	let formError = $state<unknown>(null);
	let countError = $state<string | null>(null);
	let delayError = $state<string | null>(null);
	let result = $state<string | null>(null);

	async function load(signal?: AbortSignal, silent = false) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const response = await opsFetch<ApiEnvelope<OpsProviders>>('/providers');
			providers = response.data;
			if (!providerId && providers.providers.length > 0) providerId = providers.providers[0].id;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Provider refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load providers');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	async function submitFault(event: SubmitEvent) {
		event.preventDefault();
		if (!providerId || submitting) return;
		formError = null;
		countError = null;
		delayError = null;
		result = null;
		const parsedCount = Number(count);
		if (!Number.isInteger(parsedCount) || parsedCount < 1 || parsedCount > 100) {
			countError = 'Count must be an integer between 1 and 100.';
			return;
		}
		let parsedDelay: number | null = null;
		if (scenario === 'DELAY') {
			parsedDelay = Number(delayMs);
			if (!Number.isInteger(parsedDelay) || parsedDelay < 0 || parsedDelay > 60000) {
				delayError = 'Delay must be an integer between 0 and 60000 ms.';
				return;
			}
		}
		submitting = true;
		try {
			await opsFetch<ApiEnvelope<unknown>>(`/providers/${encodeURIComponent(providerId)}/faults`, {
				method: 'POST',
				body: {
					scenario,
					...(operationId.trim() ? { operation_id: operationId.trim() } : {}),
					count: parsedCount,
					...(parsedDelay !== null ? { delay_ms: parsedDelay } : {})
				}
			});
			result = `Fault ${scenario} queued for ${providerId}${operationId.trim() ? ` (operation ${operationId.trim()})` : ''}.`;
			toastSuccess('Fault configured', result);
		} catch (err) {
			formError = err;
			toastError(err, 'Could not configure fault');
		} finally {
			submitting = false;
		}
	}

	function refresh() {
		toastInfo('Refreshing providers');
		void load();
	}

	$effect(() => {
		if (!browser) return;
		const controller = new AbortController();
		void load(controller.signal);
		return () => controller.abort();
	});
</script>

<PageHeader title="Providers" description="Configured PSP routing and deterministic sandbox fault controls. Operator-only; no provider tokens are exposed.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

<Alert.Root>
	<TriangleAlertIcon />
	<Alert.Title>Sandbox fault controls</Alert.Title>
	<Alert.Description>Faults are deterministic test scenarios applied by the mock provider. They never alter merchant money state directly; effects flow through the normal confirmation pipeline.</Alert.Description>
</Alert.Root>

{#if error}
	<ErrorAlert {error} title="Could not load providers" retry={refresh} />
{/if}

<Panel title="Provider routing" description="Lowest priority wins; ties break by provider ID.">
	{#if loading}
		<div class="flex flex-col gap-2">
			{#each [1, 2] as row (row)}<Skeleton class="h-14" />{/each}
		</div>
	{:else if providers && providers.providers.length > 0}
		<div class="mb-3 text-xs text-muted-foreground">Routing config version <span class="font-mono">{providers.version}</span></div>
		<Table.Root>
			<Table.Header>
				<Table.Row>
					<Table.Head>Provider</Table.Head>
					<Table.Head>Origin</Table.Head>
					<Table.Head>Enabled</Table.Head>
					<Table.Head class="text-right">Priority</Table.Head>
					<Table.Head>Capabilities</Table.Head>
				</Table.Row>
			</Table.Header>
			<Table.Body>
				{#each providers.providers as provider (provider.id)}
					<Table.Row>
						<Table.Cell class="font-mono text-xs font-semibold">{provider.id}</Table.Cell>
						<Table.Cell class="break-all font-mono text-xs text-muted-foreground">{provider.base_url}</Table.Cell>
						<Table.Cell>
							{#if provider.enabled}
								<Badge variant="outline" class="border-border bg-card">Enabled</Badge>
							{:else}
								<Badge variant="secondary" class="border border-border">Disabled</Badge>
							{/if}
						</Table.Cell>
						<Table.Cell class="text-right font-mono text-xs tabular">{provider.priority}</Table.Cell>
						<Table.Cell>
							<div class="flex flex-wrap gap-1">
								{#each provider.capabilities as capability (`${capability.method}-${capability.capture_mode}`)}
									<Badge variant="secondary" class="border border-border font-mono text-[0.65rem]">{capability.method} · {capability.capture_mode}</Badge>
								{/each}
							</div>
						</Table.Cell>
					</Table.Row>
				{/each}
			</Table.Body>
		</Table.Root>
	{:else}
		<Empty.Root>
			<Empty.Header>
				<Empty.Media variant="icon"><RouteIcon /></Empty.Media>
				<Empty.Title>No providers configured</Empty.Title>
				<Empty.Description>The API has no PSP_ROUTING_JSON providers available for operator fault controls.</Empty.Description>
			</Empty.Header>
		</Empty.Root>
	{/if}
</Panel>

<Panel title="Configure sandbox fault" description="Target a specific operation ID or omit it to consume the fault on the next matching provider call.">
	{#if result}
		<div class="mb-4 rounded border-2 border-border bg-success/15 p-3 text-sm" role="status">{result}</div>
	{/if}
	{#if formError}<ErrorAlert error={formError} title="Could not configure fault" class="mb-4" />{/if}
	<form onsubmit={submitFault} class="flex flex-col gap-4" novalidate>
		<Field.FieldGroup class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
			<Field.Field>
				<Field.FieldLabel for="fault-provider">Provider</Field.FieldLabel>
				<Select.Root type="single" value={providerId} onValueChange={(value) => (providerId = value)}>
					<Select.Trigger id="fault-provider" class="h-9 w-full border-2 border-border bg-background shadow-brutal-sm">
						<Select.Value placeholder="Choose provider" />
					</Select.Trigger>
					<Select.Content>
						<Select.Group>
							{#each providers?.providers ?? [] as provider (provider.id)}
								<Select.Item value={provider.id} label={provider.id}>{provider.id}</Select.Item>
							{/each}
						</Select.Group>
					</Select.Content>
				</Select.Root>
			</Field.Field>
			<Field.Field>
				<Field.FieldLabel for="fault-scenario">Scenario</Field.FieldLabel>
				<Select.Root type="single" value={scenario} onValueChange={(value) => (scenario = value)}>
					<Select.Trigger id="fault-scenario" class="h-9 w-full border-2 border-border bg-background shadow-brutal-sm">
						<Select.Value placeholder="Choose scenario" />
					</Select.Trigger>
					<Select.Content>
						<Select.Group>
							{#each scenarios as item (item)}
								<Select.Item value={item} label={item}>{item}</Select.Item>
							{/each}
						</Select.Group>
					</Select.Content>
				</Select.Root>
			</Field.Field>
			<Field.Field data-invalid={countError ? 'true' : undefined}>
				<Field.FieldLabel for="fault-count">Count</Field.FieldLabel>
				<Input id="fault-count" type="number" min="1" max="100" bind:value={count} aria-invalid={countError ? 'true' : undefined} />
				{#if countError}<Field.FieldDescription>{countError}</Field.FieldDescription>{/if}
			</Field.Field>
			<Field.Field>
				<Field.FieldLabel for="fault-operation">Operation ID <span class="text-muted-foreground">(optional)</span></Field.FieldLabel>
				<Input id="fault-operation" bind:value={operationId} placeholder="Leave blank to apply to next operation" />
			</Field.Field>
			{#if scenario === 'DELAY'}
				<Field.Field data-invalid={delayError ? 'true' : undefined}>
					<Field.FieldLabel for="fault-delay">Delay (ms)</Field.FieldLabel>
					<Input id="fault-delay" type="number" min="0" max="60000" bind:value={delayMs} aria-invalid={delayError ? 'true' : undefined} placeholder="1000" />
					{#if delayError}<Field.FieldDescription>{delayError}</Field.FieldDescription>{/if}
				</Field.Field>
			{/if}
		</Field.FieldGroup>
		<div>
			<Button type="submit" disabled={submitting || !providerId} class="nb-press border-2 border-border shadow-brutal-sm">
				{#if submitting}<Spinner data-icon="inline-start" />Configuring…{:else}<WrenchIcon data-icon="inline-start" />Configure fault{/if}
			</Button>
		</div>
	</form>
</Panel>
