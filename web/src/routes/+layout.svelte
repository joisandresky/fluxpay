<script lang="ts">
	import './layout.css';
	import { Toaster } from '#lib/components/ui/sonner/index.js';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();
</script>

<svelte:head>
	<title>FluxPay · Sandbox</title>
	<meta name="description" content="FluxPay sandbox payment orchestration dashboard" />
</svelte:head>

{@render children()}
<Toaster position="top-right" closeButton />
