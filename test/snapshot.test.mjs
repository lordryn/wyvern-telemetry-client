import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { parseReceipt, parseSnapshot } from '../protocol/snapshot.mjs';

const fixture = (name) => readFileSync(new URL('../fixtures/' + name + '-v1.json', import.meta.url));
const sample = fixture('snapshot');
const receipt = fixture('receipt');
const expected = { leaseGeneration: 7, sequence: 42 };

test('reads synthetic snapshots and validates the matching receipt', () => {
  assert.equal(parseSnapshot(sample).player_health_pct, 74);
  assert.equal(parseSnapshot(fixture('unavailable')).ship_state, null);
  assert.equal(parseReceipt(receipt, expected).received_at, '2026-12-01T18:45:10Z');
});

test('rejects values outside the v1 snapshot contract', () => {
  for (const patch of [
    { user_id: 1 }, { role: 'command' }, { player_health_pct: 101 },
    { ship_shield_pct: '62' }, { ship_state: 'docked' }, { source_state: 'unavailable' },
    { sequence: 0 }, { sequence: Number.MAX_SAFE_INTEGER + 1 }, { schema_version: 2 },
  ]) {
    assert.throws(() => parseSnapshot(Buffer.from(JSON.stringify({ ...JSON.parse(sample), ...patch }))));
  }
  assert.throws(() => parseSnapshot(Buffer.from(sample.toString().replace('"sequence":42', '"sequence":1,"sequence":42'))));
  assert.throws(() => parseSnapshot(Buffer.alloc(8193)));
  assert.throws(() => parseSnapshot(Buffer.from([0xff])));
});

test('rejects mismatched acknowledgments and invalid receipt dates', () => {
  assert.throws(() => parseReceipt(receipt, { ...expected, sequence: 43 }));
  assert.throws(() => parseReceipt(receipt, { ...expected, leaseGeneration: 8 }));
  const impossible = Buffer.from(receipt.toString().replace('12-01', '02-30'));
  assert.throws(() => parseReceipt(impossible, expected));
});
