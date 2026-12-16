<script lang="ts">
	import { goto, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import * as Sidebar from '#lib/components/ui/sidebar/index.js';
	import * as Select from '#lib/components/ui/select/index.js';
	import { Badge } from '#lib/components/ui/badge/index.js';
	import { Button } from '#lib/components/ui/button/index.js';
	import { Spinner } from '#lib/components/ui/spinner/index.js';
	import LayoutDashboardIcon from '@lucide/svelte/icons/layout-dashboard';
	import CreditCardIcon from '@lucide/svelte/icons/credit-card';
	import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
	import WalletIcon from '@lucide/svelte/icons/wallet';
	import BookOpenTextIcon from '@lucide/svelte/icons/book-open-text';
	import LandmarkIcon from '@lucide/svelte/icons/landmark';
	import HandCoinsIcon from '@lucide/svelte/icons/hand-coins';
	import KeyRoundIcon from '@lucide/svelte/icons/key-round';
	import WebhookIcon from '@lucide/svelte/icons/webhook';
	import UsersIcon from '@lucide/svelte/icons/users';
	import RouteIcon from '@lucide/svelte/icons/route';
	import LogOutIcon from '@lucide/svelte/icons/log-out';
	import { apiFetch } from '#lib/api/client.js';
	import { toastError, toastSuccess } from '#lib/feedback.js';
	import type { LayoutProps } from './$types';

	let { data, children }: LayoutProps = $props();

	const groups = [
		{
			label: 'Overview',
			items: [{ href: '/dashboard', label: 'Dashboard', icon: LayoutDashboardIcon }]
		},
		{
			label: 'Payments',
			items: [
				{ href: '/payments', label: 'Payments', icon: CreditCardIcon },
				{ href: '/refunds', label: 'Refunds', icon: RotateCcwIcon }
			]
		},
		{
			label: 'Money',
			items: [
				{ href: '/balances', label: 'Balances', icon: WalletIcon },
				{ href: '/ledger', label: 'Ledger', icon: BookOpenTextIcon },
				{ href: '/settlements', label: 'Settlements', icon: LandmarkIcon },
				{ href: '/payouts', label: 'Payouts', icon: HandCoinsIcon }
			]
		},
		{
			label: 'Settings',
			items: [
				{ href: '/settings/api-keys', label: 'API Keys', icon: KeyRoundIcon },
				{ href: '/settings/webhooks', label: 'Webhooks', icon: WebhookIcon },
				{ href: '/settings/team', label: 'Team', icon: UsersIcon },
				{ href: '/settings/routing', label: 'Routing', icon: RouteIcon },
				{ href: '/settings/api-reference', label: 'API Reference', icon: BookOpenTextIcon }
			]
		}
	];

	let loggingOut = $state(false);
	const membershipItems = $derived(
		data.memberships.map((membership) => ({
			value: membership.merchant_id,
			label: `${membership.merchant_name} · ${membership.role}`
		}))
	);

	function isActive(href: string): boolean {
		const path = page.url.pathname;
		if (href === '/payments') return path === '/payments' || path.startsWith('/payments/');
		return path === href || path.startsWith(`${href}/`);
	}

	async function changeMerchant(value: string) {
		if (!value || value === (data.activeMerchant?.merchant_id ?? '')) return;
		document.cookie = `fp_merchant=${encodeURIComponent(value)}; path=/; max-age=${60 * 60 * 24 * 30}; samesite=lax`;
		await invalidateAll();
	}

	async function logout() {
		if (loggingOut) return;
		loggingOut = true;
		try {
			await apiFetch('/auth/logout', { method: 'POST' });
			toastSuccess('Signed out');
			await goto('/login');
			await invalidateAll();
		} catch (err) {
			toastError(err, 'Logout failed');
		} finally {
			loggingOut = false;
		}
	}
</script>

<a href="#main-content" class="sr-only focus:not-sr-only focus:fixed focus:left-3 focus:top-3 focus:rounded focus:border-2 focus:border-border focus:bg-card focus:px-3 focus:py-2">
	Skip to content
</a>

<Sidebar.Provider>
	<Sidebar.Root collapsible="icon" role="navigation" aria-label="Primary navigation">
		<Sidebar.Header class="border-b-2 border-sidebar-border">
			<div class="flex items-center gap-2 px-2 py-1">
				<span class="flex size-8 items-center justify-center rounded border-2 border-border bg-primary font-display text-sm font-bold text-primary-foreground shadow-brutal-sm">FP</span>
				<div class="min-w-0 group-data-[collapsible=icon]:hidden">
					<div class="font-display text-sm font-bold leading-none">FluxPay</div>
					<div class="text-[0.65rem] text-muted-foreground">Sandbox console</div>
				</div>
			</div>
		</Sidebar.Header>
		<Sidebar.Content>
			{#each groups as group (group.label)}
				<Sidebar.Group>
					<Sidebar.GroupLabel>{group.label}</Sidebar.GroupLabel>
					<Sidebar.Menu>
						{#each group.items as item (item.href)}
							{@const Icon = item.icon}
							<Sidebar.MenuItem>
								<Sidebar.MenuButton isActive={isActive(item.href)} tooltipContent={item.label}>
									{#snippet child({ props })}
										<a href={item.href} {...props}>
											<Icon />
											<span>{item.label}</span>
										</a>
									{/snippet}
								</Sidebar.MenuButton>
							</Sidebar.MenuItem>
						{/each}
					</Sidebar.Menu>
				</Sidebar.Group>
			{/each}
		</Sidebar.Content>
		<Sidebar.Footer class="border-t-2 border-sidebar-border">
			<div class="flex flex-col gap-1 px-2 py-1 text-xs text-muted-foreground group-data-[collapsible=icon]:hidden">
				<span>All money simulated.</span>
				<span>No live payment network.</span>
			</div>
		</Sidebar.Footer>
	</Sidebar.Root>

	<Sidebar.Inset>
		<header class="flex flex-wrap items-center justify-between gap-3 border-b-2 border-border bg-card px-4 py-3">
			<div class="flex min-w-0 items-center gap-2">
				<Sidebar.Trigger />
				<Select.Root
					type="single"
					value={data.activeMerchant?.merchant_id ?? ''}
					items={membershipItems}
					onValueChange={changeMerchant}
				>
					<Select.Trigger class="h-8 max-w-[14rem] border-2 border-border bg-background shadow-brutal-sm" aria-label="Active merchant">
						<Select.Value placeholder="Select merchant" />
					</Select.Trigger>
					<Select.Content>
						<Select.Group>
							{#each data.memberships as membership (membership.merchant_id)}
								<Select.Item value={membership.merchant_id} label={`${membership.merchant_name} · ${membership.role}`}>
									<span class="truncate">{membership.merchant_name}</span>
									<span class="text-xs text-muted-foreground">({membership.role})</span>
								</Select.Item>
							{/each}
						</Select.Group>
					</Select.Content>
				</Select.Root>
				{#if data.role}
					<Badge variant="outline" class="hidden border-border bg-secondary text-secondary-foreground sm:inline-flex">
						{data.role === 'owner' ? 'Owner' : 'Viewer · read-only'}
					</Badge>
				{/if}
			</div>
			<div class="flex items-center gap-2">
				<span class="hidden max-w-[14rem] truncate text-xs text-muted-foreground sm:inline">{data.me.email}</span>
				<Button variant="outline" size="sm" onclick={logout} disabled={loggingOut} class="border-2 border-border shadow-brutal-sm">
					{#if loggingOut}
						<Spinner data-icon="inline-start" />
					{:else}
						<LogOutIcon data-icon="inline-start" />
					{/if}
					Logout
				</Button>
			</div>
		</header>
		<div class="border-b-2 border-border bg-warning px-4 py-1.5 text-center text-xs font-semibold text-warning-foreground" role="note">
			Sandbox — simulated money, no real funds. All provider confirmations are test instruments.
		</div>
		<div id="main-content" class="mx-auto flex w-full max-w-6xl flex-col gap-5 px-4 py-5 sm:px-6">
			{@render children()}
		</div>
	</Sidebar.Inset>
</Sidebar.Provider>
