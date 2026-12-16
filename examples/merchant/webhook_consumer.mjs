#!/usr/bin/env node
/**
 * Sample Node.js FluxPay webhook receiver (Node 18+, no dependencies).
 * Verifies FluxPay-Signature over `timestamp + "." + raw_body` and deduplicates by FluxPay-Event-Id.
 * Env: HOST=127.0.0.1, PORT=9090, FLUXPAY_WEBHOOK_SECRET (required).
 */
import { createHmac, timingSafeEqual } from 'node:crypto';
import { createServer } from 'node:http';

const HOST = process.env.HOST || '127.0.0.1';
const PORT = Number(process.env.PORT || 9090);
const SECRET = process.env.FLUXPAY_WEBHOOK_SECRET || '';
const TOLERANCE_SECONDS = 300;
if (!SECRET) throw new Error('FLUXPAY_WEBHOOK_SECRET is required');
const seen = new Set();

function verify(timestamp, rawBody, signatureHeader) {
	const timestampNumber = Number(timestamp);
	if (!Number.isInteger(timestampNumber) || Math.abs(Math.floor(Date.now() / 1000) - timestampNumber) > TOLERANCE_SECONDS) return false;
	if (!signatureHeader?.startsWith('v1=')) return false;
	const expected = createHmac('sha256', SECRET).update(`${timestamp}.${rawBody}`).digest();
	const received = Buffer.from(signatureHeader.slice(3), 'hex');
	return received.length === expected.length && timingSafeEqual(expected, received);
}

createServer((request, response) => {
	if (request.method === 'GET' && request.url === '/health') {
		response.writeHead(200, { 'content-type': 'application/json' });
		response.end(JSON.stringify({ ok: true }));
		return;
	}
	if (request.method !== 'POST' || request.url !== '/webhook') {
		response.writeHead(404);
		response.end();
		return;
	}
	const chunks = [];
	request.on('data', (chunk) => chunks.push(chunk));
	request.on('end', () => {
		const raw = Buffer.concat(chunks).toString('utf8');
		const eventId = String(request.headers['fluxpay-event-id'] || '');
		const timestamp = String(request.headers['fluxpay-timestamp'] || '');
		const signature = String(request.headers['fluxpay-signature'] || '');
		if (!verify(timestamp, raw, signature)) {
			response.writeHead(401, { 'content-type': 'application/json' });
			response.end(JSON.stringify({ error: 'invalid signature' }));
			return;
		}
		const duplicate = seen.has(eventId);
		if (!duplicate) seen.add(eventId);
		let event = null;
		try { event = JSON.parse(raw); } catch { /* ignore non-JSON for demo */ }
		console.log(`accepted ${eventId} duplicate=${duplicate} type=${event?.type ?? event?.event_type ?? 'unknown'}`);
		response.writeHead(200, { 'content-type': 'application/json' });
		response.end(JSON.stringify({ accepted: true, duplicate }));
	});
}).listen(PORT, HOST, () => console.log(`FluxPay Node webhook consumer listening on http://${HOST}:${PORT}/webhook`));
