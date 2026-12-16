<script lang="ts">
	import { browser } from '$app/env';
	import { page } from '$app/state';
	import * as Table from '#lib/components/ui/table/index.js';
	import * as Empty from '#lib/components/ui/empty/index.js';
	import * as Alert from '#lib/components/ui/alert/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Skeleton } from '#lib/components/ui/skeleton/index.js';
	import RouteIcon from '@lucide/svelte/icons/route';
	import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
	import InfoIcon from '@lucide/svelte/icons/info';
	import PageHeader from '#lib/components/shared/PageHeader.svelte';
	import Panel from '#lib/components/shared/Panel.svelte';
	import ErrorAlert from '#lib/components/shared/ErrorAlert.svelte';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastInfo } from '#lib/feedback.js';
	import type { ApiEnvelope, RoutingView } from '#lib/types.js';

	const merchantId = $derived(page.data.activeMerchant?.merchant_id ?? null);
	let routing = $state<RoutingView | null>(null);
	let loading = $state(true);
	let error = $state<unknown>(null);

	async function load(id: string, signal?: AbortSignal, silent = false) {
		if (!silent) {
			loading = true;
			error = null;
		}
		try {
			const response = await apiFetch<ApiEnvelope<RoutingView>>('/routing', { merchantId: id, signal });
			routing = response.data;
		} catch (err) {
			if (signal?.aborted) return;
			if (silent) toastError(err, 'Routing refresh failed');
			else {
				error = err;
				toastError(err, 'Could not load routing');
			}
		} finally {
			if (!signal?.aborted && !silent) loading = false;
		}
	}

	function refresh() {
		if (!merchantId) return;
		toastInfo('Refreshing routing');
		void load(merchantId);
	}

	$effect(() => {
		const id = merchantId;
		if (!browser || !id) return;
		const controller = new AbortController();
		void load(id, controller.signal);
		return () => controller.abort();
	});
</script>

<PageHeader title="Routing" description="Read-only view of configured provider routing for new payment attempts.">
	{#snippet actions()}
		<Button variant="outline" class="border-2 border-border shadow-brutal-sm" onclick={refresh} disabled={loading}>
			<RefreshCwIcon data-icon="inline-start" />Refresh
		</Button>
	{/snippet}
</PageHeader>

<Alert.Root>
	<InfoIcon />
	<Alert.Title>Read-only for M09</Alert.Title>
	<Alert.Description>
		Routing is loaded from server configuration at startup. This view shows sanitized provider priority and capabilities without origins or tokens. Editing routing is deferred until tenant routing persistence is designed.
	</Alert.Description>
</Alert.Root>

{#if error}
	<ErrorAlert {error} title="Could not load routing" retry={refresh} />
{/if}

<Panel title="Configured providers" description="Lowest priority number wins; ties break deterministically by provider ID.">
	{#if loading}
		<div class="flex flex-col gap-2">
			{#each [1, 2, 3] as row (row)}<Skeleton class="h-12" />{/each}
		</div>
	{:else if routing}
		<div class="mb-3 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
			<Badge variant="outline" class="border-border bg-card font-mono">version {routing.version}</Badge>
			<span class="font-mono">{routing.selection}</span>
		</div>
		{#if routing.providers.length === 0}
			<Empty.Root>
				<Empty.Header>
					<Empty.Media variant="icon"><RouteIcon /></Empty.Media>
					<Empty.Title>No providers configured</Empty.Title>
					<Empty.Description>Set PSP_ROUTING_JSON on the API and worker processes to enable provider routing.</Empty.Description>
				</Empty.Header>
			</Empty.Root>
		{:else}
			<Table.Root>
				<Table.Header>
					<Table.Row>
						<Table.Head>Provider</Table.Head>
						<Table.Head>Enabled</Table.Head>
						<Table.Head class="text-right">Priority</Table.Head>
						<Table.Head>Capabilities</Table.Head>
					</Table.Row>
				</Table.Header>
				<Table.Body>
					{#each routing.providers as provider (provider.id)}
						<Table.Row>
							<Table.Cell class="font-mono text-xs font-semibold">{provider.id}</Table.Cell>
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
										<Badge variant="secondary" class="border border-border font-mono text-[0.65rem]">
											{capability.method} · {capability.capture_mode}
										</Badge>
									{/each}
								</div>
							</Table.Cell>
						</Table.Row>
					{/each}
				</Table.Body>
			</Table.Root>
		{/if}
	{:else}
		<p class="text-sm text-muted-foreground">No routing data available.</p>
	{/if}
</Panel>
